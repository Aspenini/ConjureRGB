//! The engine driving the ASUS mainboard driver, with a stand-in for the board. Uses the driver's
//! real pauses, as they decide whether quitting during setup ends well.
#![cfg(windows)]

use rgb_backends::asus_neo::{self, Port, Report};
use rgb_core::config::{DevicePrefs, Settings, ZonePrefs};
use rgb_core::ipc::*;
use rgb_core::*;
use rgb_daemon::{CloseAura, Engine, Environment, Notify, StopReason};
use rgb_devices::mock::MockSensor;
use rgb_devices::registry::{HidId, find_hid};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ID: &str = "usb-0b05-1cd2";
type Packet = [u8; 64];

#[derive(Clone, Default)]
struct Bus(Arc<Mutex<Vec<Packet>>>);

struct Wire {
    bus: Bus,
    answers: VecDeque<Packet>,
}

impl Port for Wire {
    fn send(&mut self, report: Report) -> Result<(), DeviceError> {
        std::thread::sleep(asus_neo::PACE);
        self.bus.0.lock().unwrap().push(report.bytes());
        self.answers.extend(report.answer());
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Packet>, DeviceError> {
        Ok(self.answers.pop_front())
    }
}

impl Open for Bus {
    fn open(&self) -> Result<Opened, DeviceError> {
        let wire = Wire { bus: self.clone(), answers: VecDeque::new() };
        Ok(Opened { control: Box::new(asus_neo::Board::open(wire)?), zones: None })
    }
}

impl Backend for Bus {
    fn name(&self) -> &'static str {
        "simulated board"
    }

    fn detect(&self) -> Result<Vec<Detected>, String> {
        let id = HidId {
            vendor: 0x0b05,
            product: 0x1cd2,
            revision: 0x0100,
            interface: Some(1),
            usage_page: 0xff0a,
            usage: 1,
            feature: 0,
        };
        let entry = find_hid(id, "ROG STRIX B850-F GAMING WIFI7 NEO").unwrap();
        let info = DeviceInfo {
            id: ID.into(),
            name: entry.name.into(),
            manufacturer: entry.manufacturer.into(),
            category: entry.category,
            connection: Connection::Virtual,
            support: entry.support(),
            hardware_id: "No hardware".into(),
            driver: entry.protocol.driver_name().into(),
            zones: (entry.zones)(),
            exit_actions: entry.exit_actions.into(),
            max_fps: entry.max_fps,
            gamma: entry.gamma,
            icon: None,
        };
        Ok(vec![Detected { info, open: Some(Box::new(self.clone())) }])
    }
}

impl Bus {
    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    /// The last color each LED of a header was sent, as red, green, blue.
    fn header(&self, header: u8) -> Vec<Option<[u8; 3]>> {
        let mut leds = vec![None; 120];
        for p in self.0.lock().unwrap().iter() {
            if p[1] == 5 && p[2] == 0 && p[4] == header && p[8] == 0 {
                for i in 0..usize::from(p[16]) {
                    leds[usize::from(p[14]) + i] =
                        Some([p[19 + 3 * i], p[18 + 3 * i], p[20 + 3 * i]]);
                }
            }
        }
        leds
    }
}

fn start(name: &str, bus: &Bus) -> Engine {
    start_with(name, bus, Box::new(|| None), Box::new(|_, _| {}))
}

fn start_with(name: &str, bus: &Bus, close_aura: CloseAura, notify: Notify) -> Engine {
    let dir = std::env::temp_dir().join(format!("conjure-board-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = Engine::start(Environment {
        paths: Paths { config: dir.clone(), data: dir, instance: None },
        backends: vec![Box::new(bus.clone())],
        conflicts: Box::new(Vec::new),
        aura_installed: Box::new(|| true),
        close_aura,
        notify,
        sensors: Box::new(|sense, _| Box::new(MockSensor::new(sense))),
        sound_apps: Box::new(Vec::new),
        survey: Box::new(rgb_devices::mock::survey),
        start_at_login: Box::new(|_| Ok(())),
    });
    wait("the first scan", || !status(&engine).scanning);
    engine
}

fn status(engine: &Engine) -> Status {
    match engine.handle(Request::Status) {
        Response::Status(s) => *s,
        other => panic!("{other:?}"),
    }
}

fn wait(what: &str, ok: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !ok() {
        assert!(Instant::now() < deadline, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn enable(engine: &Engine, accept_experimental: bool) -> Response {
    let device = ID.into();
    engine.handle(Request::SetDeviceEnabled { device, enabled: true, accept_experimental })
}

fn ok(engine: &Engine, request: Request) {
    assert_eq!(engine.handle(request), Response::Ok);
}

#[test]
fn asus_lighting_is_closed_only_when_wanted() {
    let running = Arc::new(AtomicBool::new(true));
    let tries = Arc::new(AtomicUsize::new(0));
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (r, t, n) = (running.clone(), tries.clone(), notes.clone());
    let close = Box::new(move || {
        t.fetch_add(1, Ordering::SeqCst);
        r.swap(false, Ordering::SeqCst).then_some(Ok(()))
    });
    let notify = Box::new(move |title: &str, _: &str| n.lock().unwrap().push(title.into()));
    let bus = Bus::default();
    let engine = start_with("aura", &bus, close, notify);
    assert!(status(&engine).aura);
    assert_eq!(enable(&engine, true), Response::Ok);
    wait("the board to start", || status(&engine).devices[0].state == DeviceState::Active);
    assert_eq!(tries.load(Ordering::SeqCst), 0, "it is left alone unless asked for");

    // The board is set up once more, as the service may have left something on it.
    let setups = || bus.0.lock().unwrap().iter().filter(|p| p[1] == 0x21).count();
    assert_eq!(setups(), 1);
    let set = |on| {
        let settings = Settings { close_aura: on, ..status(&engine).settings };
        ok(&engine, Request::SetSettings { settings });
    };
    set(true);
    wait("the service to be closed", || !running.load(Ordering::SeqCst));
    wait("the board to start again", || setups() == 2);
    wait("the user to be told", || *notes.lock().unwrap() == ["ASUS lighting was running"]);

    set(false);
    std::thread::sleep(Duration::from_millis(50));
    running.store(true, Ordering::SeqCst);
    let before = tries.load(Ordering::SeqCst);
    ok(&engine, prefs(ExitAction::KeepLast));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(tries.load(Ordering::SeqCst), before, "nor after it was turned off");
}

#[test]
fn asus_lighting_that_cannot_be_closed_is_reported_once() {
    let tries = Arc::new(AtomicUsize::new(0));
    let notes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (t, n) = (tries.clone(), notes.clone());
    let close = Box::new(move || {
        t.fetch_add(1, Ordering::SeqCst);
        Some(Err("not allowed".to_string()))
    });
    let notify = Box::new(move |_: &str, text: &str| n.lock().unwrap().push(text.into()));
    let bus = Bus::default();
    let engine = start_with("aura-refused", &bus, close, notify);
    let settings = Settings { close_aura: true, ..status(&engine).settings };
    ok(&engine, Request::SetSettings { settings });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(tries.load(Ordering::SeqCst), 0, "no device is on that it could disturb");
    assert_eq!(enable(&engine, true), Response::Ok);
    wait("the user to be told", || *notes.lock().unwrap() == ["not allowed"]);
    std::thread::sleep(Duration::from_millis(3500));
    assert_eq!(tries.load(Ordering::SeqCst), 1);
}

#[test]
fn it_starts_with_the_gamma_its_leds_need() {
    let engine = start("gamma", &Bus::default());
    let gamma = || status(&engine).devices[0].prefs.gamma;
    assert_eq!(gamma(), 2.5);
    assert_eq!(enable(&engine, true), Response::Ok);
    assert_eq!(gamma(), 2.5, "turning it on keeps it");
    // It is only where it starts.
    let prefs = DevicePrefs { gamma: 1.8, ..status(&engine).devices[0].prefs.clone() };
    ok(&engine, Request::SetDevicePrefs { device: ID.into(), prefs: Box::new(prefs) });
    assert_eq!(gamma(), 1.8);
}

#[test]
fn the_color_it_is_left_with_is_corrected_too() {
    let bus = Bus::default();
    let engine = start("ending", &bus);
    let orange = ExitAction::StaticColor { color: Rgb::new(255, 128, 0) };
    let Request::SetDevicePrefs { device, mut prefs } = prefs(orange) else { panic!() };
    (prefs.gamma, prefs.brightness) = (2.5, 0.5);
    ok(&engine, Request::SetDevicePrefs { device, prefs });
    assert_eq!(enable(&engine, true), Response::Ok);
    wait("the board to start", || bus.header(2)[0].is_some());
    engine.stop(StopReason::Exit);
    assert_eq!(bus.header(0)[0], Some([255, 46, 0]), "less green, and as bright as chosen");
}

/// 12 LEDs on header 1 and 7 on header 3.
fn prefs(exit: ExitAction) -> Request {
    let zone = |n| ZonePrefs { leds: Some(n), ..Default::default() };
    let zones = [("header-1".to_string(), zone(12)), ("header-3".to_string(), zone(7))].into();
    let prefs = DevicePrefs { exit: Some(exit), zones, ..Default::default() };
    Request::SetDevicePrefs { device: ID.into(), prefs: Box::new(prefs) }
}

fn choose(engine: &Engine, effect: &str) {
    let effect = Some(format!("org.conjurergb.{effect}"));
    ok(engine, Request::SetLighting { change: LightingChange { effect, ..Default::default() } });
}

#[test]
fn logo_and_headers_follow_the_effect() {
    let bus = Bus::default();
    let engine = start("effect", &bus);
    assert!(matches!(enable(&engine, false), Response::Error { .. }), "it has to be confirmed");
    ok(&engine, prefs(ExitAction::TurnOff));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(bus.count(), 0, "nothing is sent before that");

    choose(&engine, "rainbow");
    assert_eq!(enable(&engine, true), Response::Ok);
    wait("the board to start", || status(&engine).devices[0].state == DeviceState::Active);
    wait("the first picture", || bus.header(2)[0].is_some());
    let before = (Instant::now(), bus.count());
    std::thread::sleep(Duration::from_millis(1000));
    let rate = (bus.count() - before.1) as f64 / before.0.elapsed().as_secs_f64();
    // The logo and two headers at 12.8 pictures a second.
    assert!((100.0..=245.0).contains(&rate), "{rate} reports a second");

    let lit = |h| bus.header(h).iter().filter(|c| c.is_some_and(|c| c != [0; 3])).count();
    assert_eq!([lit(0), lit(1), lit(2)], [12, 0, 7]);
    assert!(bus.header(1).iter().all(Option::is_none), "an empty header is left alone");
    let fans = bus.header(0);
    // The rainbow is a closed circle, so the last LED may match the first.
    assert!(fans[..12].windows(2).all(|w| w[0] != w[1]), "each LED has its own color: {fans:?}");
    eprintln!("{rate:.0} reports a second; fans {:?}", &fans[..12]);

    engine.stop(StopReason::Exit);
    assert_eq!([lit(0), lit(1), lit(2)], [0; 3], "off, as chosen for quitting");
    let after = bus.count();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(bus.count(), after, "and silent");
}

#[test]
fn quitting_during_setup_still_ends_as_chosen() {
    let bus = Bus::default();
    let engine = start("quit", &bus);
    let blue = Rgb::new(0, 0, 255);
    ok(&engine, prefs(ExitAction::StaticColor { color: blue }));
    assert_eq!(enable(&engine, true), Response::Ok);
    wait("setup to begin", || bus.count() > 3);
    let begun = Instant::now();
    engine.stop(StopReason::Exit);
    assert!(begun.elapsed() < Duration::from_millis(3800), "{:?}", begun.elapsed());
    let packets = bus.0.lock().unwrap();
    assert_eq!(packets.last().unwrap()[18..21], [0, 0, 255], "{:02x?}", packets.last());
    assert_eq!(packets.iter().filter(|p| p[1] == 0x21).count(), 1);
}
