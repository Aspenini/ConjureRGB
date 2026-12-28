//! The whole engine against simulated devices: no hardware, no pipe, no window.

use rgb_core::config::{Config, DevicePrefs, Playback, WakeAction, ZonePrefs};
use rgb_core::ipc::*;
use rgb_core::*;
use rgb_daemon::{Engine, Environment, StopReason};
use rgb_devices::mock::{MockBackend, MockDevice, MockSensor};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GPU: &str = "mock:gpu";
const BOARD: &str = "mock:motherboard";
const MOUSE: &str = "mock:mouse";

/// A simulated sensor that knows whether it is in use.
struct Counted(MockSensor, Arc<AtomicUsize>);

impl Sensor for Counted {
    fn read(&mut self, live: &mut Live) {
        self.0.read(live);
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Rig {
    engine: Engine,
    /// Sensors in use.
    sensors: Arc<AtomicUsize>,
    /// What each sound sensor was opened for.
    listened: Arc<Mutex<Vec<Listen>>>,
    backend: MockBackend,
    paths: Paths,
}

impl Rig {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("conjure-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = Paths { config: dir.clone(), data: dir, instance: None };
        Rig::at(paths, MockBackend::demo())
    }

    fn at(paths: Paths, backend: MockBackend) -> Self {
        let sensors = Arc::new(AtomicUsize::new(0));
        let count = sensors.clone();
        let listened = Arc::new(Mutex::new(Vec::new()));
        let chosen = listened.clone();
        let engine = Engine::start(Environment {
            paths: paths.clone(),
            backends: vec![Box::new(backend.clone())],
            conflicts: Box::new(Vec::new),
            aura_installed: Box::new(|| false),
            close_aura: Box::new(|| None),
            notify: Box::new(|_, _| {}),
            sound_apps: Box::new(|| {
                vec![SoundApp { file: "Player.exe".into(), name: "Player".into() }]
            }),
            survey: Box::new(rgb_devices::mock::survey),
            sensors: Box::new(move |sense, listen| {
                if sense == Sense::Sound {
                    chosen.lock().unwrap().push(listen.clone());
                }
                count.fetch_add(1, Ordering::SeqCst);
                Box::new(Counted(MockSensor::new(sense), count.clone()))
            }),
            start_at_login: Box::new(|_| Ok(())),
        });
        let rig = Rig { engine, sensors, listened, backend, paths };
        rig.until("the first scan", |s| !s.scanning);
        rig
    }

    fn status(&self) -> Status {
        match self.engine.handle(Request::Status) {
            Response::Status(s) => *s,
            other => panic!("{other:?}"),
        }
    }

    fn until(&self, what: &str, ok: impl Fn(&Status) -> bool) -> Status {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = self.status();
            if ok(&status) {
                return status;
            }
            assert!(Instant::now() < deadline, "waited too long for {what}: {status:#?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn ok(&self, request: Request) {
        let response = self.engine.handle(request.clone());
        assert!(!matches!(response, Response::Error { .. }), "{request:?} -> {response:?}");
    }

    fn enable(&self, id: &str) {
        self.set_enabled(id, true);
        self.until("control to start", |s| device(s, id).state == DeviceState::Active);
    }

    fn set_enabled(&self, id: &str, enabled: bool) {
        self.ok(Request::SetDeviceEnabled {
            device: id.into(),
            enabled,
            accept_experimental: true,
        });
    }

    fn lighting(&self, change: LightingChange) {
        self.ok(Request::SetLighting { change });
    }

    fn mock(&self, id: &str) -> MockDevice {
        self.backend.devices.lock().unwrap().iter().find(|d| d.info.id == id).unwrap().clone()
    }
}

fn device<'a>(status: &'a Status, id: &str) -> &'a DeviceStatus {
    status.devices.iter().find(|d| d.info.id == id).unwrap()
}

#[test]
fn devices_are_asked_only_if_the_user_wants_that() {
    let rig = Rig::new("hardware");
    let survey = |ask| match rig.engine.handle(Request::Hardware { ask }) {
        Response::Hardware { report } => *report,
        other => panic!("{other:?}"),
    };
    assert!(survey(false).usb.iter().all(|d| d.asked.is_none()));
    let report = survey(true);
    assert!(report.usb.iter().any(|d| d.asked.is_some()));
    assert_eq!(report.app, env!("CARGO_PKG_VERSION"));
    let (mut wire, sent) = (Vec::new(), Response::Hardware { report: Box::new(report) });
    send(&mut wire, &sent).unwrap();
    assert_eq!(receive::<Response>(&mut wire.as_slice()).unwrap(), Some(sent));
}

fn effect(id: &str) -> LightingChange {
    LightingChange { effect: Some(format!("org.conjurergb.{id}")), ..Default::default() }
}

fn wait(what: &str, ok: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < deadline, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn nothing_is_touched_until_enabled() {
    let rig = Rig::new("untouched");
    std::thread::sleep(Duration::from_millis(100));
    for d in rig.backend.devices.lock().unwrap().iter() {
        assert_eq!(d.record(), Default::default(), "{}", d.info.name);
    }
    rig.enable(MOUSE);
    wait("frames", || rig.mock(MOUSE).record().frames > 2);
    assert_eq!(rig.mock(GPU).record().opened, 0);
    rig.engine.stop(StopReason::Exit);
    assert_eq!(rig.mock(GPU).record(), Default::default());
}

#[test]
fn experimental_needs_confirmation_and_unsupported_never_starts() {
    let rig = Rig::new("confirm");
    let ask = |id: &str, accept_experimental| {
        rig.engine.handle(Request::SetDeviceEnabled {
            device: id.into(),
            enabled: true,
            accept_experimental,
        })
    };
    assert!(matches!(ask(BOARD, false), Response::Error { .. }));
    assert!(matches!(ask("mock:keyboard", true), Response::Error { .. }));
    assert!(!device(&rig.status(), BOARD).prefs.enabled);
    assert_eq!(ask(BOARD, true), Response::Ok);
    rig.until("start", |s| device(s, BOARD).state == DeviceState::Active);
    // Remembered from then on.
    rig.set_enabled(BOARD, false);
    assert_eq!(ask(BOARD, false), Response::Ok);
}

#[test]
fn a_still_effect_is_written_once() {
    let rig = Rig::new("still");
    rig.lighting(effect("static"));
    rig.enable(GPU);
    wait("a frame", || rig.mock(GPU).record().frames == 1);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(rig.mock(GPU).record().frames, 1);
    // A change is written at once, and a paused moving effect is still too.
    rig.lighting(LightingChange { brightness: Some(0.5), ..Default::default() });
    wait("the change", || rig.mock(GPU).record().frames == 2);
    rig.lighting(LightingChange { paused: Some(true), ..effect("rainbow") });
    wait("the new effect", || rig.mock(GPU).record().frames >= 3);
    let frames = rig.mock(GPU).record().frames;
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(rig.mock(GPU).record().frames, frames);
}

#[test]
fn updates_respect_the_device_limit() {
    let rig = Rig::new("limit");
    rig.backend.devices.lock().unwrap()[0].info.max_fps = 10.0;
    // The limit is read when the device is first seen.
    let rig = Rig::at(rig.paths.clone(), rig.backend.clone());
    rig.lighting(effect("rainbow"));
    rig.enable(GPU);
    rig.enable(MOUSE);
    std::thread::sleep(Duration::from_millis(1000));
    let (gpu, mouse) = (rig.mock(GPU).record().frames, rig.mock(MOUSE).record().frames);
    assert!((5..=12).contains(&gpu), "{gpu} writes in a second");
    assert!((15..=36).contains(&mouse), "{mouse} writes in a second");
}

#[test]
fn exit_behaviour_follows_preferences_and_abilities() {
    let rig = Rig::new("exit");
    let red = ExitAction::StaticColor { color: Rgb::new(255, 0, 0) };
    let set = |id: &str, exit| {
        let prefs = DevicePrefs { exit: Some(exit), ..Default::default() };
        rig.engine.handle(Request::SetDevicePrefs { device: id.into(), prefs: Box::new(prefs) })
    };
    for id in [GPU, MOUSE, BOARD] {
        rig.enable(id);
    }
    assert_eq!(set(GPU, red), Response::Ok);
    assert!(matches!(set(GPU, ExitAction::Release), Response::Error { .. }), "not offered");
    assert!(device(&rig.status(), GPU).prefs.enabled, "preferences do not switch it off");
    rig.engine.stop(StopReason::Exit);
    assert_eq!(rig.mock(GPU).record().finished, [red]);
    assert_eq!(rig.mock(MOUSE).record().finished, [ExitAction::KeepLast]);

    let rig = Rig::at(rig.paths.clone(), rig.backend.clone());
    rig.until("restart", |s| device(s, MOUSE).state == DeviceState::Active);
    rig.engine.stop(StopReason::Shutdown);
    assert_eq!(rig.mock(MOUSE).record().finished[1..], [ExitAction::TurnOff]);
}

#[test]
fn disabling_releases_and_reenabling_waits_its_turn() {
    let rig = Rig::new("disable");
    rig.enable(MOUSE);
    for _ in 0..20 {
        rig.set_enabled(MOUSE, false);
        rig.set_enabled(MOUSE, true);
    }
    rig.set_enabled(MOUSE, false);
    rig.engine.stop(StopReason::Exit);
    let record = rig.mock(MOUSE).record();
    assert_eq!(record.opened as usize, record.finished.len(), "every open was closed");
    assert!(record.finished.iter().all(|a| *a == ExitAction::Release));
}

#[test]
fn unplugging_and_returning() {
    let rig = Rig::new("hotplug");
    rig.enable(GPU);
    rig.enable(MOUSE);
    let mouse = rig.backend.devices.lock().unwrap().remove(2);
    *mouse.broken.lock().unwrap() = true;
    rig.engine.rescan();
    rig.until("disconnection", |s| device(s, MOUSE).state == DeviceState::Disconnected);
    assert_eq!(device(&rig.status(), GPU).state, DeviceState::Active, "others carry on");
    *mouse.broken.lock().unwrap() = false;
    rig.backend.devices.lock().unwrap().push(mouse);
    rig.engine.rescan();
    rig.until("reconnection", |s| device(s, MOUSE).state == DeviceState::Active);
}

#[test]
fn a_failed_device_is_retried() {
    let rig = Rig::new("retry");
    rig.enable(GPU);
    let gpu = rig.mock(GPU);
    *gpu.broken.lock().unwrap() = true;
    rig.until("failure", |s| matches!(device(s, GPU).state, DeviceState::Failed { .. }));
    *gpu.broken.lock().unwrap() = false;
    rig.until("recovery", |s| device(s, GPU).state == DeviceState::Active);
}

#[test]
fn sleep_and_wake() {
    let rig = Rig::new("sleep");
    rig.enable(GPU);
    rig.enable(MOUSE);
    let prefs = DevicePrefs { wake: Some(WakeAction::LeaveAlone), ..Default::default() };
    rig.ok(Request::SetDevicePrefs { device: MOUSE.into(), prefs: Box::new(prefs) });
    rig.engine.suspend();
    let frames = rig.mock(GPU).record().frames;
    assert_eq!(rig.mock(GPU).record().finished, [ExitAction::TurnOff]);
    rig.engine.rescan();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.mock(GPU).record().frames, frames, "nothing is written while asleep");
    rig.engine.resume();
    let status = rig.until("waking", |s| device(s, GPU).state == DeviceState::Active);
    assert_eq!(device(&status, MOUSE).state, DeviceState::Asleep);
}

#[test]
fn choices_survive_a_restart() {
    let rig = Rig::new("restart");
    rig.enable(MOUSE);
    rig.lighting(LightingChange { speed: Some(2.0), brightness: Some(0.4), ..effect("wave") });
    let set = |value: rexf::Value| {
        rig.engine.handle(Request::SetParameter {
            effect: "org.conjurergb.wave".into(),
            parameter: "waves".into(),
            value: Some(value),
        })
    };
    assert_eq!(set(rexf::Value::Number(3.0)), Response::Ok);
    assert!(matches!(set(rexf::Value::Number(300.0)), Response::Error { .. }));
    let before = rig.status();
    rig.engine.stop(StopReason::Exit);
    let saved = Config::load(&rig.paths.config_file()).0;
    assert_eq!(saved.lighting, before.lighting);
    let rig = Rig::at(rig.paths.clone(), rig.backend.clone());
    assert_eq!(rig.status().lighting, before.lighting);
    rig.until("the mouse", |s| device(s, MOUSE).state == DeviceState::Active);
}

#[test]
fn identify_flashes_then_returns() {
    let rig = Rig::new("identify");
    let identify = || rig.engine.handle(Request::Identify { device: GPU.into() });
    assert!(matches!(identify(), Response::Error { .. }), "not while it is off");
    rig.lighting(effect("static"));
    rig.enable(GPU);
    wait("a frame", || rig.mock(GPU).record().frames == 1);
    let normal = rig.mock(GPU).record().last;
    assert_eq!(identify(), Response::Ok);
    wait("white", || rig.mock(GPU).record().last.iter().all(|c| *c == Rgb::WHITE));
    wait("black", || rig.mock(GPU).record().last.iter().all(|c| *c == Rgb::BLACK));
    wait("the effect", || rig.mock(GPU).record().last == normal);
}

#[test]
fn deleting_the_selected_effect_falls_back() {
    let rig = Rig::new("delete");
    let source = include_str!("../../../spec/rexf/examples/keyframes.rexf");
    let imported = rig.engine.handle(Request::ImportEffect { source: source.into(), select: true });
    let Response::Imported { effect, .. } = imported else { panic!("{imported:?}") };
    assert_eq!(rig.status().lighting.effect, effect);
    rig.ok(Request::DeleteEffect { effect });
    assert_eq!(rig.status().lighting.effect, "org.conjurergb.neon-shift");
}

#[test]
fn an_edited_effect_is_shown_at_once_and_kept() {
    let rig = Rig::new("edit");
    rig.enable(GPU);
    let source = |color: &str| {
        format!(
            r#"{{"rexf":"1.0","metadata":{{"name":"Mine"}},"duration":1,
            "layers":[{{"type":"solid","color":"{color}"}}]}}"#
        )
    };
    let import = Request::ImportEffect { source: source("#ff0000"), select: true };
    let Response::Imported { effect: id, .. } = rig.engine.handle(import) else { panic!() };
    let shows = |color: Rgb| rig.mock(GPU).record().last.iter().all(|c| *c == color);
    wait("red", || shows(Rgb::new(255, 0, 0)));
    let edit = |effect: &str, source: String| {
        rig.engine.handle(Request::EditEffect { effect: effect.into(), source })
    };
    let refused = |r: Response| matches!(r, Response::Error { .. });
    assert!(!refused(edit(&id, source("#0000ff"))));
    wait("blue", || shows(Rgb::new(0, 0, 255)));
    assert!(refused(edit(&id, "{}".into())));
    assert!(refused(edit("org.conjurergb.static", source("#0000ff"))));

    rig.engine.stop(StopReason::Exit);
    let rig = Rig::at(rig.paths.clone(), rig.backend.clone());
    assert_eq!(rig.status().lighting.effect, id);
    wait("blue again", || rig.mock(GPU).record().last.iter().all(|c| *c == Rgb::new(0, 0, 255)));
}

#[test]
fn one_led_can_be_lit_alone_to_count_them() {
    let rig = Rig::new("one-led");
    let show = |zone: &str, index| {
        let led = Some(OneLed { zone: zone.into(), index });
        rig.engine.handle(Request::ShowLed { device: BOARD.into(), led })
    };
    let refused = |r: Response| matches!(r, Response::Error { .. });
    assert!(refused(show("argb-2", 0)), "not while the device is off");
    rig.lighting(effect("static"));
    rig.enable(BOARD);
    // Five fixed LEDs, 30 on the first header and none on the second.
    wait("the effect", || rig.mock(BOARD).record().last.len() == 35);
    let before = rig.mock(BOARD).record().last;
    assert!(refused(show("argb-2", 120)), "past the end of the header");
    assert!(refused(show("shroud", 0)), "its length is known");
    assert!(refused(show("attic", 0)));

    for (zone, index, length, place) in
        [("argb-2", 0, 155, 35), ("argb-2", 119, 155, 154), ("argb-1", 40, 125, 45)]
    {
        assert_eq!(show(zone, index), Response::Ok);
        wait("one LED", || {
            let last = rig.mock(BOARD).record().last;
            last.len() == length
                && last.iter().enumerate().all(|(i, c)| (*c == Rgb::WHITE) == (i == place))
                && last.iter().filter(|c| **c != Rgb::BLACK).count() == 1
        });
        let only = device(&rig.status(), BOARD).only.clone();
        assert_eq!(only, Some(OneLed { zone: zone.into(), index }));
    }
    rig.ok(Request::ShowLed { device: BOARD.into(), led: None });
    wait("the effect again", || rig.mock(BOARD).record().last == before);
    assert_eq!(device(&rig.status(), BOARD).only, None);

    // Saving the number that was found ends it too, and so does turning the device off.
    assert_eq!(show("argb-2", 7), Response::Ok);
    let zones = [("argb-2".to_string(), ZonePrefs { leds: Some(8), ..Default::default() })];
    let prefs = Box::new(DevicePrefs { zones: zones.into(), ..Default::default() });
    rig.ok(Request::SetDevicePrefs { device: BOARD.into(), prefs });
    wait("eight more LEDs", || rig.mock(BOARD).record().last.len() == 43);
    assert_eq!(show("argb-2", 7), Response::Ok);
    rig.set_enabled(BOARD, false);
    assert_eq!(device(&rig.status(), BOARD).only, None);
}

#[test]
fn sound_is_followed_only_while_a_lit_device_shows_it() {
    let rig = Rig::new("sound");
    let open = |count| wait("sensors", || rig.sensors.load(Ordering::SeqCst) == count);
    rig.lighting(effect("music"));
    std::thread::sleep(Duration::from_millis(50));
    open(0);
    assert_eq!(rig.status().live, None, "nothing is on");

    rig.enable(GPU);
    open(1);
    let sum = |frame: &[Rgb]| frame.iter().map(|c| u32::from(c.r) + u32::from(c.g)).sum::<u32>();
    let (mut least, mut most) = (u32::MAX, 0);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1200) {
        let now = sum(&rig.mock(GPU).record().last);
        (least, most) = (least.min(now), most.max(now));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(most > least * 3, "the beat shows: {least} to {most}");
    assert!(rig.status().live.is_some());

    let paused = |on| LightingChange { paused: Some(on), ..Default::default() };
    rig.lighting(paused(true));
    open(0);
    rig.lighting(paused(false));
    open(1);
    rig.lighting(effect("gpu-temperature"));
    rig.until("a temperature", |s| {
        s.live.as_ref().is_some_and(|l| l.gpu_temperature.is_some() && l.bass == 0.0)
    });
    open(1);
    rig.lighting(effect("static"));
    open(0);
    assert_eq!(rig.until("no readings", |s| s.live.is_none()).live, None);

    rig.lighting(effect("music"));
    open(1);
    rig.set_enabled(GPU, false);
    open(0);
    rig.enable(GPU);
    open(1);
    rig.engine.suspend();
    open(0);
    rig.engine.resume();
    open(1);
    rig.engine.stop(StopReason::Exit);
    open(0);
}

#[test]
fn releasing_a_device_that_cannot_be_released() {
    let kinds = [ExitKind::Rainbow, ExitKind::TurnOff, ExitKind::KeepLast];
    assert_eq!(ExitAction::Release.supported_by(&kinds), ExitAction::Rainbow);
    assert_eq!(ExitAction::Release.supported_by(&kinds[1..]), ExitAction::KeepLast);
    assert_eq!(ExitAction::Rainbow.supported_by(&kinds[1..]), ExitAction::KeepLast);
}

#[test]
fn only_the_chosen_app_is_followed() {
    let rig = Rig::new("listen");
    let Response::SoundApps { apps } = rig.engine.handle(Request::SoundApps) else {
        panic!("no list of apps");
    };
    let app = Listen::App(apps[0].clone());
    let choose = |listen: &Listen| {
        rig.lighting(LightingChange { listen: Some(listen.clone()), ..Default::default() });
    };
    let heard = || rig.listened.lock().unwrap().clone();
    choose(&app);
    rig.lighting(effect("music"));
    rig.enable(GPU);
    wait("the app", || heard() == [app.clone()]);
    // Neither the same choice nor another effect's settings open it again.
    choose(&app);
    rig.lighting(LightingChange { brightness: Some(0.5), ..Default::default() });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(heard().len(), 1);
    assert_eq!(rig.status().lighting.listen, app);
    choose(&Listen::Everything);
    wait("everything", || heard() == [app.clone(), Listen::Everything]);
    wait("one sensor", || rig.sensors.load(Ordering::SeqCst) == 1);
}

#[test]
fn album_covers_are_looked_for_only_when_wanted() {
    let rig = Rig::new("cover");
    rig.lighting(effect("music"));
    rig.enable(GPU);
    let source = |source: &str| {
        rig.ok(Request::SetParameter {
            effect: "org.conjurergb.music".into(),
            parameter: "source".into(),
            value: Some(rexf::Value::Text(source.into())),
        });
    };
    let sensors = |n| wait("the sensors", || rig.sensors.load(Ordering::SeqCst) == n);
    let cover = || rig.status().live.is_some_and(|l| !l.cover.is_empty() && l.level > 0.0);
    sensors(1);
    source("cover");
    sensors(2);
    wait("the cover", cover);
    source("own");
    sensors(1);
    wait("no cover", || !cover());
    rig.lighting(effect("screen"));
    wait("the screen", || rig.status().live.is_some_and(|l| l.screen.len() == 16));
    sensors(1);
}

#[test]
fn each_effect_keeps_its_own_speed_and_brightness() {
    let rig = Rig::new("playback");
    rig.enable(GPU);
    let brightest = || {
        let frame = rig.mock(GPU).record().last;
        frame.iter().map(|c| c.r.max(c.g).max(c.b)).max().unwrap_or(0)
    };
    rig.lighting(effect("static"));
    wait("full brightness", || brightest() == 255);
    rig.lighting(LightingChange {
        speed: Some(2.0),
        brightness: Some(0.2),
        reverse: Some(true),
        ..Default::default()
    });
    wait("the dimmer effect", || brightest() == 51);
    // An effect that has not been changed is not affected, neither here nor after a restart.
    rig.lighting(effect("rainbow"));
    wait("full brightness again", || brightest() == 255);
    assert_eq!(rig.status().lighting.now(), Playback::default());
    rig.engine.stop(StopReason::Exit);
    let rig = Rig::at(rig.paths.clone(), rig.backend.clone());
    rig.lighting(effect("static"));
    let own = Playback { speed: 2.0, brightness: 0.2, reverse: true };
    assert_eq!(rig.status().lighting.now(), own);
}

#[test]
fn a_color_test_shows_only_that_color() {
    let rig = Rig::new("colors");
    let ask = |test| rig.engine.handle(Request::TestColors { device: GPU.into(), test });
    assert!(matches!(ask(Some(ColorTest::All)), Response::Error { .. }), "it is off");
    rig.enable(GPU);
    let shows = |ok: fn(&Rgb) -> bool| {
        let frame = rig.mock(GPU).record().last;
        !frame.is_empty() && frame.iter().all(ok)
    };
    let testing = || device(&rig.status(), GPU).testing;
    assert_eq!(ask(Some(ColorTest::All)), Response::Ok);
    assert_eq!(testing(), Some(TestColor::Red), "it begins with red");
    wait("plain red", || shows(|c| c.r > 90 && c.g == 0 && c.b == 0));
    let frames = rig.mock(GPU).record().frames;
    wait("it to keep moving", || rig.mock(GPU).record().frames > frames + 3);
    for (color, ok) in [
        (TestColor::Green, (|c| c.g > 90 && c.r == 0 && c.b == 0) as fn(&Rgb) -> bool),
        (TestColor::Blue, |c| c.b > 90 && c.r == 0 && c.g == 0),
        (TestColor::Amber, |c| c.r > c.g && c.g > c.b && c.b > 0),
    ] {
        assert_eq!(ask(Some(ColorTest::Only(color))), Response::Ok);
        assert_eq!(testing(), Some(color));
        wait(color.label(), || shows(ok));
    }
    // The device's own settings apply, and changing them does not end the test.
    let prefs = DevicePrefs { gain: [1.0, 0.0, 0.0], ..Default::default() };
    rig.ok(Request::SetDevicePrefs { device: GPU.into(), prefs: Box::new(prefs) });
    wait("amber without green and blue", || shows(|c| c.r > 90 && c.g == 0 && c.b == 0));
    assert_eq!(testing(), Some(TestColor::Amber));
    assert_eq!(ask(None), Response::Ok);
    assert_eq!(testing(), None);
    ask(Some(ColorTest::All));
    rig.set_enabled(GPU, false);
    assert_eq!(testing(), None, "turning it off ends the test");
}

#[test]
fn switching_profiles_changes_lighting_and_devices() {
    let rig = Rig::new("profiles");
    let name = |name: &str| name.to_string();
    let off = |id: &str| device(&rig.status(), id).state == DeviceState::Off;
    rig.lighting(LightingChange { brightness: Some(0.5), ..effect("static") });
    rig.enable(GPU);
    rig.enable(MOUSE);
    rig.ok(Request::AddProfile { name: name("Night") });
    let status = rig.status();
    assert_eq!(
        (status.profile, status.profiles),
        (name("Night"), vec![name("Default"), name("Night")])
    );
    rig.lighting(LightingChange { paused: Some(true), ..effect("rainbow") });
    rig.set_enabled(GPU, false);
    wait("the card to be given up", || rig.mock(GPU).record().finished.len() == 1);

    rig.ok(Request::UseProfile { name: name("Default") });
    let status = rig.until("the card", |s| device(s, GPU).state == DeviceState::Active);
    assert_eq!(status.lighting.effect, "org.conjurergb.static");
    assert_eq!(status.lighting.now().brightness, 0.5);
    let brightest =
        || rig.mock(MOUSE).record().last.iter().map(|c| c.r.max(c.g).max(c.b)).max().unwrap_or(0);
    wait("half brightness", || brightest() == 128);

    rig.ok(Request::UseProfile { name: name("Night") });
    assert!(off(GPU) && !off(MOUSE));
    assert_eq!(rig.status().lighting.effect, "org.conjurergb.rainbow");
    assert!(!rig.engine.is_paused());
    let gone = rig.engine.handle(Request::UseProfile { name: name("Gaming") });
    assert!(matches!(gone, Response::Error { .. }));

    // Both are still there after a restart.
    rig.engine.stop(StopReason::Exit);
    let rig = Rig::at(rig.paths.clone(), rig.backend.clone());
    assert_eq!(rig.engine.profiles(), (vec![name("Default"), name("Night")], name("Night")));
    rig.ok(Request::UseProfile { name: name("Default") });
    rig.until("the card again", |s| device(s, GPU).state == DeviceState::Active);
}

#[test]
fn a_profile_does_not_turn_on_what_was_never_confirmed() {
    let rig = Rig::new("unconfirmed");
    rig.enable(BOARD);
    rig.ok(Request::AddProfile { name: "Night".into() });
    rig.set_enabled(BOARD, false);
    rig.ok(Request::ForgetDevice { device: BOARD.into() });
    let opened = rig.mock(BOARD).record().opened;
    rig.ok(Request::UseProfile { name: "Default".into() });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.mock(BOARD).record().opened, opened);
    assert!(!device(&rig.status(), BOARD).prefs.enabled);
}
