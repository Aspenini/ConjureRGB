use crate::worker::{Event, Worker};
use rgb_core::config::{Config, DevicePrefs, Lifecycle, Settings, WakeAction};
use rgb_core::hardware::Hardware;
use rgb_core::ipc::*;
use rgb_core::*;
use rgb_effects::{Clock, Correction, Layout, Library, Player};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Starts following something, and for sound whose.
pub type OpenSensor = Box<dyn Fn(Sense, &Listen) -> Box<dyn Sensor> + Send + Sync>;

/// What the engine needs from the program around it.
/// Stops ASUS's lighting service. `None` if it is not running.
pub type CloseAura = Box<dyn Fn() -> Option<Result<(), String>> + Send + Sync>;

/// Shows a title and a text outside of the window.
pub type Notify = Box<dyn Fn(&str, &str) + Send + Sync>;

pub struct Environment {
    pub paths: Paths,
    pub backends: Vec<Box<dyn Backend>>,
    /// Names other lighting software that is running.
    pub conflicts: Box<dyn Fn() -> Vec<String> + Send + Sync>,
    pub aura_installed: Box<dyn Fn() -> bool + Send + Sync>,
    /// Called only while the user wants it closed.
    pub close_aura: CloseAura,
    pub notify: Notify,
    /// Starts following sound or a temperature. Called only while an effect needs it.
    pub sensors: OpenSensor,
    /// The apps whose sound could be followed.
    pub sound_apps: Box<dyn Fn() -> Vec<SoundApp> + Send + Sync>,
    /// Describes the PC's hardware for a report. Sends questions to devices only if told to.
    pub survey: Box<dyn Fn(bool) -> Hardware + Send + Sync>,
    /// Adds or removes the login entry.
    pub start_at_login: Box<dyn Fn(bool) -> Result<(), String> + Send + Sync>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Exit,
    Shutdown,
}

/// How long an identified device flashes: three slow flashes, well under the rate that can
/// trouble people with photosensitive epilepsy.
const IDENTIFY: Duration = Duration::from_millis(3000);
const IDENTIFY_HALF: u128 = 500;
/// How long one LED stays lit alone if nobody asks for another.
const ONE_LED: Duration = Duration::from_secs(120);
/// How long each color of a test that goes through all of them is shown.
const TEST_COLOR: Duration = Duration::from_secs(6);
/// How long a test stays on one color.
const TEST_HOLD: Duration = Duration::from_secs(300);
/// Longer than the slowest driver takes to start, and within the five seconds Windows gives a
/// program when it shuts down.
const STOP_LIMIT: Duration = Duration::from_millis(4000);
/// Windows gives programs about two seconds before it suspends them.
const SUSPEND_LIMIT: Duration = Duration::from_millis(1500);
const SAVE_DELAY: Duration = Duration::from_millis(500);
const RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRIES: u32 = 5;
const CONFLICTS_AGE: Duration = Duration::from_secs(5);

pub struct Engine {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

struct Shared {
    environment: Environment,
    log: Logger,
    state: Mutex<State>,
    /// Wakes the animator.
    changed: Condvar,
    tasks: Sender<Task>,
}

/// How often to look whether ASUS's lighting service runs, while it is to be closed.
const AURA_CHECK: Duration = Duration::from_secs(3);
/// When it was closed this often within this time, something keeps starting it.
const AURA_TRIES: (usize, Duration) = (3, Duration::from_secs(600));

/// Keeps ASUS's lighting service closed.
#[derive(Default)]
struct AuraWatch {
    next: Option<Instant>,
    closed: Vec<Instant>,
    /// It did not work, and the user has been told.
    given_up: bool,
}

enum Task {
    Scan,
    /// Scan shortly, because a device dropped out or may still be waking up.
    ScanSoon,
    Save,
    Stop,
}

struct State {
    config: Config,
    library: Library,
    clock: Clock,
    player: Option<Player>,
    /// Open only while a lit device shows an effect that follows them.
    sensors: Vec<(Sense, Box<dyn Sensor>)>,
    live: Option<Live>,
    devices: BTreeMap<String, Device>,
    conflicts: Vec<String>,
    conflicts_at: Instant,
    aura: bool,
    revision: u64,
    effects_revision: u64,
    scanning: bool,
    notice: Option<String>,
    suspended: bool,
    stopping: bool,
    generation: u64,
}

/// A device that is present, or was earlier in this run.
struct Device {
    info: DeviceInfo,
    backend: usize,
    open: Option<Arc<dyn Open>>,
    state: DeviceState,
    worker: Option<Worker>,
    /// Tells the current worker's reports from those of an earlier one.
    generation: u64,
    layout: Layout,
    correction: Correction,
    /// For the color it is left with, which has a brightness of its own.
    ending: Correction,
    /// The frame being rendered, and the last one handed to the worker.
    frame: Vec<Rgb>,
    shown: Vec<Rgb>,
    stale: bool,
    identify: Option<Instant>,
    alone: Option<Alone>,
    test: Option<Test>,
    retries: u32,
}

/// A device showing plain colors.
struct Test {
    which: ColorTest,
    start: Instant,
    /// What it showed last.
    color: TestColor,
}

impl Test {
    /// The color for a moment, or `None` once the test is over.
    fn color(&self, elapsed: Duration) -> Option<TestColor> {
        match self.which {
            ColorTest::Only(color) => (elapsed < TEST_HOLD).then_some(color),
            ColorTest::All => {
                let step = elapsed.as_secs_f64() / TEST_COLOR.as_secs_f64();
                TestColor::ALL.get(step as usize).copied()
            }
        }
    }
}

/// One LED lit by itself.
struct Alone {
    led: OneLed,
    /// Lengths of all zones, with the LED's own at its longest.
    zones: Vec<usize>,
    /// The LED's place among all of them.
    place: usize,
    until: Instant,
}

impl Alone {
    fn new(led: OneLed, info: &DeviceInfo, layout: &Layout, now: Instant) -> Result<Self, String> {
        let at = info.zones.iter().position(|z| z.id == led.zone).ok_or("there is no such zone")?;
        let most = info.zones[at].resizable_to.ok_or("the number of LEDs there is known")?;
        if led.index >= most {
            return Err(format!("there are at most {most} LEDs there"));
        }
        let mut zones = layout.zones().to_vec();
        zones[at] = most;
        let place = zones[..at].iter().sum::<usize>() + led.index;
        Ok(Alone { led, zones, place, until: now + ONE_LED })
    }
}

impl Device {
    fn is_running(&self) -> bool {
        matches!(self.state, DeviceState::Active | DeviceState::Starting)
    }

    /// Gives the device up if it is being driven, using `action` or the nearest it supports.
    fn finish(&mut self, action: ExitAction, state: DeviceState) {
        if self.is_running()
            && let Some(worker) = &self.worker
        {
            let action = match action.supported_by(&self.info.exit_actions) {
                ExitAction::StaticColor { color: c } => {
                    ExitAction::StaticColor { color: self.ending.apply([c.r, c.g, c.b]) }
                }
                other => other,
            };
            worker.finish(action);
        }
        self.stop_showing();
        self.state = state;
    }

    /// Ends whatever is shown in place of the effect.
    fn stop_showing(&mut self) {
        self.identify = None;
        self.alone = None;
        self.test = None;
        self.stale = true;
    }

    /// Lets it start afresh, after a problem too.
    fn turn_on(&mut self) {
        self.retries = 0;
        if matches!(self.state, DeviceState::Failed { .. } | DeviceState::Asleep) {
            self.state = DeviceState::Off;
        }
    }

    /// Gives it up because the user no longer wants it controlled.
    fn turn_off(&mut self, prefs: &DevicePrefs, all: &Lifecycle) {
        let release = self.info.exit_actions.contains(&ExitKind::Release);
        let action = if release { ExitAction::Release } else { prefs.exit.unwrap_or(all.exit) };
        let next = match self.state {
            DeviceState::Disconnected => DeviceState::Disconnected,
            DeviceState::Unsupported => DeviceState::Unsupported,
            _ => DeviceState::Off,
        };
        self.finish(action, next);
    }
}

impl Engine {
    pub fn start(environment: Environment) -> Self {
        let (config, problem) = Config::load(&environment.paths.config_file());
        let log = Logger::new(&environment.paths.log_file(), config.settings.log_level);
        log.info(format_args!("engine {} started", env!("CARGO_PKG_VERSION")));
        let (library, problems) = Library::load(&environment.paths.effects_dir());
        for p in problem.iter().chain(&problems) {
            log.warn(p);
        }
        let now = Instant::now();
        let mut state = State {
            clock: Clock::new(now, 0.0, 1.0),
            config,
            library,
            player: None,
            sensors: Vec::new(),
            live: None,
            devices: BTreeMap::new(),
            conflicts: Vec::new(),
            aura: false,
            conflicts_at: now,
            revision: 1,
            effects_revision: 1,
            scanning: true,
            notice: problem,
            suspended: false,
            stopping: false,
            generation: 0,
        };
        state.load_player();
        state.update_rate(now);
        let (tasks, inbox) = channel();
        let _ = tasks.send(Task::Scan);
        let shared = Arc::new(Shared {
            environment,
            log,
            state: Mutex::new(state),
            changed: Condvar::new(),
            tasks,
        });
        let spawn = |name: &str, body: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new()
                .name(name.into())
                .stack_size(512 * 1024)
                .spawn(body)
                .expect("the system can start a thread")
        };
        let (a, h) = (shared.clone(), shared.clone());
        let threads = vec![
            spawn("animator", Box::new(move || a.animate())),
            spawn("housekeeping", Box::new(move || h.keep_house(&inbox))),
        ];
        Engine { shared, threads: Mutex::new(threads) }
    }

    /// Carries out a client's request. [`Request::Quit`] is only acknowledged; the caller ends
    /// the program by calling [`Engine::stop`].
    pub fn handle(&self, request: Request) -> Response {
        self.shared.handle(request).unwrap_or_else(|message| Response::Error { message })
    }

    /// Looks for devices again, after something was plugged in or pulled out.
    pub fn rescan(&self) {
        self.shared.send(Task::Scan);
    }

    /// The names of all profiles, and that of the one in use.
    pub fn profiles(&self) -> (Vec<String>, String) {
        let state = self.shared.lock();
        (state.config.profiles(), state.config.profile.clone())
    }

    pub fn is_paused(&self) -> bool {
        self.shared.lock().config.lighting.paused
    }

    /// Applies each device's sleep behaviour. Returns once that is done or time is up.
    pub fn suspend(&self) {
        self.shared.log.info("the system is going to sleep");
        let mut state = self.shared.lock();
        state.suspended = true;
        state.sensors.clear();
        state.live = None;
        let State { devices, config, .. } = &mut *state;
        for (id, device) in devices.iter_mut().filter(|(_, d)| d.is_running()) {
            let own = config.devices.get(id).and_then(|p| p.sleep);
            device.finish(own.unwrap_or(config.settings.lifecycle.sleep), DeviceState::Asleep);
        }
        state.touch();
        drop(state);
        self.shared.wait_for_workers(SUSPEND_LIMIT);
    }

    pub fn resume(&self) {
        let mut state = self.shared.lock();
        if std::mem::take(&mut state.suspended) {
            state.touch();
            self.shared.log.info("the system woke up");
            // USB devices come back over the next moments.
            self.shared.send(Task::ScanSoon);
        }
    }

    /// Stops the animation, applies each device's exit behaviour and saves settings.
    pub fn stop(&self, reason: StopReason) {
        let shared = &self.shared;
        {
            let mut state = shared.lock();
            if std::mem::replace(&mut state.stopping, true) {
                return;
            }
            state.sensors.clear();
            let State { devices, config, .. } = &mut *state;
            for (id, device) in devices {
                let (prefs, all) = (config.devices.get(id), &config.settings.lifecycle);
                let action = match reason {
                    StopReason::Exit => prefs.and_then(|p| p.exit).unwrap_or(all.exit),
                    StopReason::Shutdown => prefs.and_then(|p| p.shutdown).unwrap_or(all.shutdown),
                };
                device.finish(action, DeviceState::Off);
            }
        }
        shared.changed.notify_all();
        shared.send(Task::Stop);
        shared.wait_for_workers(STOP_LIMIT);
        let threads = std::mem::take(&mut *self.threads.lock().unwrap_or_else(|e| e.into_inner()));
        // A scan stuck inside a system call must not hold up shutdown.
        let deadline = Instant::now() + Duration::from_millis(500);
        while threads.iter().any(|t| !t.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        shared.save();
        shared.log.info("engine stopped");
    }
}

impl State {
    fn touch(&mut self) {
        self.revision += 1;
    }

    /// Gets the selected effect ready, with its values, direction and brightness. Falls back to
    /// the first effect if it no longer exists.
    fn load_player(&mut self) {
        let lighting = &mut self.config.lighting;
        let effect = self.library.get(&lighting.effect).or(self.library.effects().first());
        self.player = effect.and_then(|effect| {
            lighting.effect.clone_from(&effect.id);
            let values = lighting.parameters.get(&effect.id).cloned().unwrap_or_default();
            Player::new(&effect.document, &values, lighting.now().reverse).ok()
        });
        self.arrange_all();
    }

    fn update_rate(&mut self, now: Instant) {
        let lighting = &self.config.lighting;
        self.clock.set_rate(now, if lighting.paused { 0.0 } else { lighting.now().speed });
    }

    /// Applies a device's preferences to how it is drawn.
    fn arrange(&mut self, id: &str) {
        let Some(device) = self.devices.get_mut(id) else { return };
        let default = DevicePrefs::first(&device.info);
        let prefs = self.config.devices.get(id).unwrap_or(&default);
        device.layout = Layout::new(&device.info.zones, prefs);
        device.correction = Correction::new(prefs, self.config.lighting.now().brightness);
        device.ending = Correction::new(&DevicePrefs { brightness: 1.0, ..prefs.clone() }, 1.0);
        device.stale = true;
    }

    fn arrange_all(&mut self) {
        let ids: Vec<String> = self.devices.keys().cloned().collect();
        ids.iter().for_each(|id| self.arrange(id));
    }

    /// Draws one frame. Returns how long to wait before the next, or `None` if nothing will move
    /// until something changes.
    fn draw(&mut self, now: Instant) -> Option<Duration> {
        let time = self.clock.time(now);
        let player = self.player.as_mut()?;
        player.set_live(self.live.as_ref());
        player.set_time(time);
        let mut moving = self.clock.is_running() && player.moves_after(time);
        let mut fastest = 0f32;
        let mut changed = false;
        for device in self.devices.values_mut().filter(|d| d.state == DeviceState::Active) {
            let Some(worker) = &device.worker else { continue };
            fastest = fastest.max(device.info.max_fps);
            if device.alone.as_ref().is_some_and(|a| a.until <= now) {
                device.alone = None;
                device.stale = true;
                changed = true;
            }
            if let Some(alone) = &device.alone {
                device.frame.clear();
                device.frame.resize(alone.zones.iter().sum(), Rgb::BLACK);
                device.frame[alone.place] = Rgb::WHITE;
                if std::mem::take(&mut device.stale) || device.frame != device.shown {
                    worker.show(&device.frame, &alone.zones);
                    device.shown.clone_from(&device.frame);
                }
                // Keeps the clock running until this ends.
                moving = true;
                continue;
            }
            let flashing = device.identify.map(|start| now.saturating_duration_since(start));
            match flashing.filter(|elapsed| *elapsed < IDENTIFY) {
                Some(elapsed) => {
                    let lit = (elapsed.as_millis() / IDENTIFY_HALF).is_multiple_of(2);
                    let color = if lit { Rgb::WHITE } else { Rgb::BLACK };
                    device.layout.fill(color, &device.correction, &mut device.frame);
                    moving = true;
                }
                None => {
                    device.identify = None;
                    let (layout, correction) = (&device.layout, &device.correction);
                    let test = device.test.as_mut().and_then(|test| {
                        let elapsed = now.saturating_duration_since(test.start);
                        let color = test.color(elapsed)?;
                        changed |= std::mem::replace(&mut test.color, color) != color;
                        Some((color.color(), elapsed.as_secs_f64()))
                    });
                    if let Some((color, elapsed)) = test {
                        layout.wave(color, elapsed, correction, &mut device.frame);
                        moving = true;
                    } else {
                        changed |= device.test.take().is_some();
                        layout.render(player.sampler(), correction, &mut device.frame);
                    }
                }
            }
            if std::mem::take(&mut device.stale) || device.frame != device.shown {
                worker.show(&device.frame, device.layout.zones());
                device.shown.clone_from(&device.frame);
            }
        }
        if changed {
            self.touch();
        }
        let fps = fastest.min(self.config.settings.fps as f32);
        (moving && fps > 0.0).then(|| Duration::from_secs_f32(1.0 / fps))
    }

    fn status(&self) -> Status {
        let devices = self.devices.iter().map(|(id, d)| DeviceStatus {
            info: d.info.clone(),
            prefs: {
                let chosen = self.config.devices.get(id).cloned();
                chosen.unwrap_or_else(|| DevicePrefs::first(&d.info))
            },
            state: d.state.clone(),
            writes: d.worker.as_ref().map_or(0, Worker::writes),
            only: d
                .alone
                .as_ref()
                .filter(|_| d.state == DeviceState::Active)
                .map(|a| a.led.clone()),
            testing: d.test.as_ref().filter(|_| d.state == DeviceState::Active).map(|t| t.color),
        });
        Status {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").into(),
            revision: self.revision,
            effects_revision: self.effects_revision,
            lighting: self.config.lighting.clone(),
            time: self.clock.time(Instant::now()),
            settings: self.config.settings.clone(),
            profile: self.config.profile.clone(),
            profiles: self.config.profiles(),
            devices: devices.collect(),
            conflicts: self.conflicts.clone(),
            aura: self.aura,
            scanning: self.scanning,
            live: self.live.clone(),
            notice: self.notice.clone(),
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, task: Task) {
        let _ = self.tasks.send(task);
    }

    fn animate(&self) {
        let mut deadline = Instant::now();
        let mut state = self.lock();
        while !state.stopping {
            let now = Instant::now();
            self.follow(&mut state);
            match state.draw(now) {
                Some(period) => {
                    // Deadlines are absolute, so the time a frame takes does not add up.
                    deadline += period;
                    if deadline < now {
                        deadline = now + period;
                    }
                    drop(state);
                    std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                    state = self.lock();
                }
                None => state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }

    /// Reads what the effect follows. Nothing is listened to unless a device shows it.
    fn follow(&self, state: &mut State) {
        let lit = state.clock.is_running()
            && state.devices.values().any(|d| d.state == DeviceState::Active);
        let wanted = state.player.as_ref().filter(|_| lit).map_or(&[][..], |p| p.senses());
        state.sensors.retain(|(sense, _)| wanted.contains(sense));
        for sense in wanted {
            if !state.sensors.iter().any(|(s, _)| s == sense) {
                state.sensors.push((
                    *sense,
                    (self.environment.sensors)(*sense, &state.config.lighting.listen),
                ));
            }
        }
        let live = (!state.sensors.is_empty()).then(|| {
            let mut live = Live::default();
            state.sensors.iter_mut().for_each(|(_, sensor)| sensor.read(&mut live));
            live
        });
        if live.is_some() != state.live.is_some() {
            state.touch();
        }
        state.live = live;
    }

    fn keep_house(self: &Arc<Self>, inbox: &Receiver<Task>) {
        let (mut scan_at, mut save_at) = (None::<Instant>, None::<Instant>);
        let mut aura = AuraWatch::default();
        loop {
            self.watch_aura(&mut aura);
            let next = scan_at.into_iter().chain(save_at).chain(aura.next).min();
            let task = match next {
                Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match task {
                Ok(Task::Scan) => scan_at = Some(now),
                Ok(Task::ScanSoon) => scan_at = scan_at.or(Some(now + RETRY_DELAY)),
                Ok(Task::Save) => save_at = save_at.or(Some(now + SAVE_DELAY)),
                Ok(Task::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if save_at.is_some_and(|at| at <= now) {
                save_at = None;
                self.save();
            }
            if scan_at.is_some_and(|at| at <= now) {
                scan_at = None;
                self.scan();
            }
        }
    }

    fn save(&self) {
        let (config, effects) = {
            let mut state = self.lock();
            (state.config.clone(), state.library.save())
        };
        let settings = config.save(&self.environment.paths.config_file());
        let problems = [
            settings.err().map(|e| format!("Settings could not be saved: {e}")),
            effects.err().map(|e| format!("An edited effect could not be saved: {e}")),
        ];
        for problem in problems.into_iter().flatten() {
            self.log.warn(format_args!("{problem}"));
            let mut state = self.lock();
            state.notice = Some(problem);
            state.touch();
        }
    }

    /// Closes ASUS's lighting service if it is time to look, the user wants that, and there is a
    /// device it could get in the way of.
    fn watch_aura(self: &Arc<Self>, watch: &mut AuraWatch) {
        let wanted = {
            let state = self.lock();
            let any = state.config.devices.values().any(|d| d.enabled);
            state.config.settings.close_aura && any && !state.stopping
        };
        if !wanted {
            *watch = AuraWatch::default();
            return;
        }
        let now = Instant::now();
        if watch.given_up || watch.next.is_some_and(|at| at > now) {
            return;
        }
        watch.next = Some(now + AURA_CHECK);
        let Some(result) = (self.environment.close_aura)() else { return };
        let (tries, within) = AURA_TRIES;
        watch.closed.retain(|at| now.duration_since(*at) < within);
        watch.closed.push(now);
        let (title, text) = match &result {
            Err(e) => ("ASUS lighting could not be closed", e.as_str()),
            Ok(()) if watch.closed.len() < tries => (
                "ASUS lighting was running",
                "ConjureRGB closed it so that they don't fight over your lights.",
            ),
            Ok(()) => (
                "ASUS lighting keeps coming back",
                "ConjureRGB closed it again, but will now leave it alone. Turn its lighting off \
                 in Armoury Crate.",
            ),
        };
        watch.given_up = result.is_err() || watch.closed.len() >= tries;
        if watch.given_up {
            watch.next = None;
        }
        self.log.info(format_args!("{title}. {text}"));
        (self.environment.notify)(title, text);
        let conflicts = (self.environment.conflicts)();
        let mut state = self.lock();
        state.conflicts = conflicts;
        state.touch();
        if result.is_ok() {
            // It may have left colors or settings of its own on the board.
            for device in state.devices.values_mut().filter(|d| d.info.manufacturer == "ASUS") {
                if device.is_running() {
                    device.finish(ExitAction::KeepLast, DeviceState::Off);
                } else if matches!(device.state, DeviceState::Failed { .. }) {
                    device.turn_on();
                }
            }
            self.start_enabled(&mut state);
        }
    }

    fn scan(self: &Arc<Self>) {
        let found: Vec<_> = self.environment.backends.iter().map(|b| b.detect()).collect();
        let conflicts = (self.environment.conflicts)();
        let aura = (self.environment.aura_installed)();
        let mut state = self.lock();
        if state.stopping {
            return;
        }
        state.aura = aura;
        state.conflicts = conflicts;
        state.conflicts_at = Instant::now();
        state.scanning = false;
        let mut seen: Vec<String> = Vec::new();
        for (index, result) in found.into_iter().enumerate() {
            let name = self.environment.backends[index].name();
            match result {
                Ok(devices) => {
                    for detected in devices {
                        seen.push(detected.info.id.clone());
                        self.merge(&mut state, index, detected);
                    }
                }
                // Not knowing is different from the devices being gone.
                Err(e) => {
                    self.log.warn(format_args!("{name}: detection failed: {e}"));
                    let known = state.devices.iter().filter(|(_, d)| d.backend == index);
                    seen.extend(known.map(|(id, _)| id.clone()));
                }
            }
        }
        let State { devices, config, .. } = &mut *state;
        devices.retain(|id, device| {
            if seen.contains(id) {
                return true;
            }
            if device.state != DeviceState::Disconnected {
                self.log.info(format_args!("{} was disconnected", device.info.name));
                device.finish(ExitAction::KeepLast, DeviceState::Disconnected);
                device.open = None;
            }
            config.devices.get(id).is_some_and(|p| p.enabled)
        });
        state.touch();
        self.start_enabled(&mut state);
    }

    fn merge(&self, state: &mut State, backend: usize, detected: Detected) {
        let id = detected.info.id.clone();
        if let Some(known) = state.devices.get_mut(&id) {
            known.open = detected.open.map(Arc::from);
            if known.state == DeviceState::Disconnected {
                self.log.info(format_args!("{} was reconnected", known.info.name));
                known.info = detected.info;
                known.state = DeviceState::Off;
                known.retries = 0;
                state.arrange(&id);
            }
            return;
        }
        let info = detected.info;
        self.log.info(format_args!(
            "found {} ({}, {})",
            info.name,
            info.hardware_id,
            info.support.label()
        ));
        if let Some(prefs) = state.config.devices.get_mut(&id) {
            prefs.name.clone_from(&info.name);
        }
        let device = Device {
            state: if info.is_supported() { DeviceState::Off } else { DeviceState::Unsupported },
            backend,
            open: detected.open.map(Arc::from),
            info,
            worker: None,
            generation: 0,
            layout: Layout::default(),
            correction: Correction::new(&DevicePrefs::default(), 1.0),
            ending: Correction::new(&DevicePrefs::default(), 1.0),
            frame: Vec::new(),
            shown: Vec::new(),
            stale: true,
            identify: None,
            alone: None,
            test: None,
            retries: 0,
        };
        state.devices.insert(id.clone(), device);
        state.arrange(&id);
    }

    /// Takes control of every device the user has enabled that is present and not yet running.
    fn start_enabled(self: &Arc<Self>, state: &mut State) {
        if state.suspended || state.stopping {
            return;
        }
        let State { devices, config, generation, .. } = state;
        for (id, device) in devices {
            let Some(prefs) = config.devices.get(id).filter(|p| p.enabled) else { continue };
            let allowed = match device.info.support {
                Support::Verified => true,
                Support::Experimental { .. } => prefs.accepted_experimental,
                Support::Unsupported { .. } => false,
            };
            let ready = match device.state {
                DeviceState::Off => true,
                DeviceState::Asleep => {
                    prefs.wake.unwrap_or(config.settings.lifecycle.wake) == WakeAction::Resume
                }
                DeviceState::Failed { .. } => {
                    device.retries += 1;
                    device.retries <= MAX_RETRIES
                }
                _ => false,
            };
            let Some(open) = device.open.clone().filter(|_| allowed && ready) else { continue };
            *generation += 1;
            device.generation = *generation;
            let (shared, id, current) = (self.clone(), id.clone(), *generation);
            let report = move |event| shared.on_event(&id, current, event);
            match Worker::start(open, device.info.max_fps, device.worker.take(), report) {
                Ok(worker) => {
                    device.worker = Some(worker);
                    device.state = DeviceState::Starting;
                }
                Err(e) => device.state = DeviceState::Failed { message: e.to_string() },
            }
        }
    }

    fn on_event(&self, id: &str, generation: u64, event: Event) {
        let mut state = self.lock();
        let Some(device) = state.devices.get_mut(id).filter(|d| d.generation == generation) else {
            return;
        };
        let name = &device.info.name;
        match event {
            Event::Opened(zones) if device.state == DeviceState::Starting => {
                self.log.info(format_args!("{name}: lighting control started"));
                device.state = DeviceState::Active;
                if let Some(zones) = zones {
                    device.info.zones = zones;
                }
                state.arrange(id);
            }
            Event::Opened(_) => {}
            Event::Finished(None) => self.log.info(format_args!("{name}: lighting control ended")),
            Event::Finished(Some(problem)) => {
                self.log
                    .warn(format_args!("{name}: the final lighting was not applied: {problem}"));
            }
            Event::Failed(error) => {
                self.log.warn(format_args!("{name}: {error}"));
                if device.is_running() {
                    device.stop_showing();
                    device.state = DeviceState::Failed { message: error.to_string() };
                    if matches!(error, DeviceError::Unexpected(_)) {
                        // Do not keep talking to something that is not what it should be.
                        device.retries = MAX_RETRIES;
                    } else if device.retries < MAX_RETRIES {
                        self.send(Task::ScanSoon);
                    }
                }
            }
        }
        state.touch();
        self.changed.notify_all();
    }

    fn wait_for_workers(&self, limit: Duration) {
        let deadline = Instant::now() + limit;
        let busy = || {
            self.lock().devices.values().any(|d| d.worker.as_ref().is_some_and(|w| !w.is_done()))
        };
        while busy() {
            if Instant::now() >= deadline {
                self.log.warn("a device did not finish in time");
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn handle(self: &Arc<Self>, request: Request) -> Result<Response, String> {
        // These take time, so they run before the state is locked.
        let refreshed = match &request {
            Request::Status if self.lock().conflicts_at.elapsed() > CONFLICTS_AGE => {
                Some((self.environment.conflicts)())
            }
            Request::Diagnostics => return Ok(Response::Diagnostics { report: self.report() }),
            Request::SoundApps => {
                return Ok(Response::SoundApps { apps: (self.environment.sound_apps)() });
            }
            Request::Hardware { ask } => {
                self.log.info(format_args!("hardware report, devices asked: {ask}"));
                let report = Box::new(Hardware {
                    app: env!("CARGO_PKG_VERSION").into(),
                    software: (self.environment.conflicts)(),
                    ..(self.environment.survey)(*ask)
                });
                return Ok(Response::Hardware { report });
            }
            Request::SetSettings { settings } => {
                self.apply_start_at_login(settings)?;
                None
            }
            _ => None,
        };
        let mut guard = self.lock();
        let state = &mut *guard;
        let now = Instant::now();
        let mut response = Response::Ok;
        match request {
            Request::Status => {
                if let Some(conflicts) = refreshed {
                    state.conflicts_at = now;
                    if conflicts != state.conflicts {
                        state.conflicts = conflicts;
                        state.touch();
                    }
                }
                return Ok(Response::Status(Box::new(state.status())));
            }
            Request::Effects => {
                let effects = state.library.effects().iter().map(|e| EffectEntry {
                    id: e.id.clone(),
                    built_in: e.file.is_none(),
                    document: e.document.clone(),
                });
                return Ok(Response::Effects { effects: effects.collect() });
            }
            Request::Quit => return Ok(Response::Ok),
            Request::Diagnostics | Request::SoundApps | Request::Hardware { .. } => {
                unreachable!("answered above")
            }
            Request::SetLighting { mut change } => {
                if let Some(name) = &change.effect {
                    let found = state.library.find(name).ok_or("there is no such effect")?;
                    change.effect = Some(found.id.clone());
                }
                let before = state.config.lighting.clone();
                change.apply(&mut state.config.lighting);
                let lighting = &state.config.lighting;
                if lighting.listen != before.listen {
                    // It is opened again for the new choice.
                    state
                        .sensors
                        .retain(|(sense, _)| !matches!(sense, Sense::Sound | Sense::Cover));
                }
                let restart = lighting.effect != before.effect;
                let (playback, played) = (lighting.now(), before.now());
                if change.effect.is_some() || playback.reverse != played.reverse {
                    state.load_player();
                } else if playback.brightness != played.brightness {
                    state.arrange_all();
                }
                if restart {
                    state.clock.restart(now);
                }
                state.update_rate(now);
            }
            Request::SetParameter { effect, parameter, value } => {
                let found = state.library.find(&effect).ok_or("there is no such effect")?;
                let known = found.document.parameters.iter().find(|p| p.id == parameter);
                let known = known.ok_or("the effect has no such parameter")?;
                if value.as_ref().is_some_and(|v| !known.accepts(v)) {
                    return Err(format!("that value does not suit {}", known.label()));
                }
                let stored = &mut state.config.lighting.parameters;
                let mut values = stored.get(&found.id).cloned().unwrap_or_default();
                match value.filter(|v| *v != known.default_value()) {
                    Some(value) => values.insert(parameter, value),
                    None => values.remove(&parameter),
                };
                if values.is_empty() {
                    stored.remove(&found.id);
                } else {
                    stored.insert(found.id.clone(), values);
                }
                if found.id == state.config.lighting.effect {
                    state.load_player();
                }
            }
            Request::SetDeviceEnabled { device: id, enabled, accept_experimental } => {
                let device = state.devices.get_mut(&id).ok_or("there is no such device")?;
                let prefs = state.config.devices.entry(id.clone());
                let prefs = prefs.or_insert_with(|| DevicePrefs::first(&device.info));
                if enabled {
                    match &device.info.support {
                        Support::Unsupported { reason } => {
                            return Err(format!("{} is not supported. {reason}", device.info.name));
                        }
                        Support::Experimental { note }
                            if !prefs.accepted_experimental && !accept_experimental =>
                        {
                            return Err(format!(
                                "the driver for {} is experimental and has to be confirmed. {note}",
                                device.info.name
                            ));
                        }
                        Support::Experimental { .. } => prefs.accepted_experimental = true,
                        Support::Verified => {}
                    }
                    device.turn_on();
                } else {
                    device.turn_off(prefs, &state.config.settings.lifecycle);
                }
                prefs.enabled = enabled;
                prefs.name.clone_from(&device.info.name);
                state
                    .devices
                    .retain(|k, d| *k != id || enabled || d.state != DeviceState::Disconnected);
                self.start_enabled(state);
            }
            Request::SetDevicePrefs { device: id, prefs } => {
                let device = state.devices.get(&id).ok_or("there is no such device")?;
                let can = |a: &Option<ExitAction>| {
                    a.is_none_or(|a| device.info.exit_actions.contains(&a.kind()))
                };
                if ![prefs.exit, prefs.shutdown, prefs.sleep].iter().all(can) {
                    return Err(format!("{} does not support that behavior", device.info.name));
                }
                let stored = state.config.devices.entry(id.clone()).or_default();
                *stored = DevicePrefs {
                    name: device.info.name.clone(),
                    enabled: stored.enabled,
                    accepted_experimental: stored.accepted_experimental,
                    ..*prefs
                };
                stored.sanitize();
                if let Some(device) = state.devices.get_mut(&id) {
                    device.alone = None;
                }
                state.arrange(&id);
            }
            Request::ForgetDevice { device: id } => {
                if let Some(device) = state.devices.get(&id)
                    && device.is_running()
                {
                    return Err("turn the device off before forgetting it".into());
                }
                state.config.devices.remove(&id).ok_or("there is nothing saved for that device")?;
                for profile in state.config.other_profiles.values_mut() {
                    profile.devices.remove(&id);
                }
                state.devices.retain(|k, d| *k != id || d.state != DeviceState::Disconnected);
                state.arrange(&id);
            }
            Request::Identify { device: id } => {
                let device = state.devices.get_mut(&id).ok_or("there is no such device")?;
                if device.state != DeviceState::Active {
                    return Err("only a device that is turned on can be identified".into());
                }
                device.identify = Some(now);
            }
            Request::ShowLed { device: id, led } => {
                let device = state.devices.get_mut(&id).ok_or("there is no such device")?;
                let alone = match led {
                    Some(_) if device.state != DeviceState::Active => {
                        return Err("only a device that is turned on can show an LED".into());
                    }
                    Some(led) => Some(Alone::new(led, &device.info, &device.layout, now)?),
                    None => None,
                };
                device.stop_showing();
                device.alone = alone;
            }
            Request::TestColors { device: id, test } => {
                let device = state.devices.get_mut(&id).ok_or("there is no such device")?;
                if test.is_some() && device.state != DeviceState::Active {
                    return Err("only a device that is turned on can show colors".into());
                }
                device.stop_showing();
                device.test = test.map(|which| Test {
                    which,
                    start: now,
                    color: match which {
                        ColorTest::All => TestColor::ALL[0],
                        ColorTest::Only(color) => color,
                    },
                });
            }
            Request::UseProfile { name } => {
                let before = state.config.clone();
                state.config.use_profile(&name)?;
                if state.config.profile != before.profile {
                    self.log.info(format_args!("profile {} is in use", state.config.profile));
                    let State { config, devices, .. } = &mut *state;
                    for (id, prefs) in &config.devices {
                        let was = before.devices.get(id).is_some_and(|p| p.enabled);
                        match devices.get_mut(id) {
                            Some(device) if prefs.enabled && !was => device.turn_on(),
                            Some(device) if was && !prefs.enabled => {
                                device.turn_off(prefs, &config.settings.lifecycle);
                            }
                            _ => {}
                        }
                    }
                    devices.retain(|id, d| {
                        d.state != DeviceState::Disconnected
                            || config.devices.get(id).is_some_and(|p| p.enabled)
                    });
                    if state.config.lighting.listen != before.lighting.listen {
                        state
                            .sensors
                            .retain(|(sense, _)| !matches!(sense, Sense::Sound | Sense::Cover));
                    }
                    state.load_player();
                    state.clock.restart(now);
                    state.update_rate(now);
                    self.start_enabled(state);
                }
            }
            Request::AddProfile { name } => state.config.add_profile(&name)?,
            Request::RenameProfile { name } => state.config.rename_profile(&name)?,
            Request::DeleteProfile { name } => state.config.delete_profile(&name)?,
            Request::Rescan => {
                state.devices.values_mut().for_each(|d| d.retries = 0);
                state.scanning = true;
                state.notice = None;
                self.send(Task::Scan);
            }
            Request::SetSettings { settings } => {
                state.config.settings = settings;
                state.config.sanitize();
                self.log.set_level(state.config.settings.log_level);
            }
            Request::ImportEffect { source, select } => {
                let (effect, warnings) = state.library.import(&source)?;
                state.effects_revision += 1;
                if select || effect == state.config.lighting.effect {
                    state.config.lighting.effect.clone_from(&effect);
                    state.clock.restart(now);
                    state.load_player();
                    state.update_rate(now);
                }
                response = Response::Imported { effect, warnings };
            }
            Request::EditEffect { effect, source } => {
                state.library.replace(&effect, &source)?;
                state.config.lighting.parameters.remove(&effect);
                state.effects_revision += 1;
                if effect == state.config.lighting.effect {
                    state.load_player();
                }
            }
            Request::DeleteEffect { effect } => {
                state.library.delete(&effect)?;
                state.config.forget_effect(&effect);
                state.effects_revision += 1;
                state.load_player();
                state.update_rate(now);
            }
        }
        state.touch();
        drop(guard);
        self.changed.notify_all();
        self.send(Task::Save);
        Ok(response)
    }

    fn apply_start_at_login(&self, settings: &Settings) -> Result<(), String> {
        if settings.start_at_login == self.lock().config.settings.start_at_login {
            return Ok(());
        }
        (self.environment.start_at_login)(settings.start_at_login)
            .map_err(|e| format!("start at login could not be changed: {e}"))
    }

    /// Everything useful in a problem report, without serial numbers or file paths.
    fn report(&self) -> String {
        let status = self.lock().status();
        let mut out = String::new();
        let _ = writeln!(out, "ConjureRGB {} on {}", status.version, std::env::consts::OS);
        let l = &status.lighting;
        let _ = writeln!(
            out,
            "Effect {} at {:.0}% brightness, {}x speed{}",
            l.effect,
            l.now().brightness * 100.0,
            l.now().speed,
            if l.paused { ", paused" } else { "" }
        );
        let conflicts =
            if status.conflicts.is_empty() { "none".into() } else { status.conflicts.join(", ") };
        let _ = writeln!(out, "Other lighting software: {conflicts}\n\nDevices");
        for d in &status.devices {
            let i = &d.info;
            let _ = writeln!(out, "  {} {} [{}]", i.manufacturer, i.name, i.hardware_id);
            let driver = if i.driver.is_empty() { "none" } else { &i.driver };
            let _ = writeln!(out, "    driver {driver}, {}", i.support.label());
            let _ = writeln!(
                out,
                "    enabled {}, {:?}, {} writes",
                d.prefs.enabled, d.state, d.writes
            );
            for z in &i.zones {
                let _ = writeln!(out, "    zone {}: {} LEDs", z.id, d.prefs.leds(z));
            }
        }
        for backend in &self.environment.backends {
            let text = backend.diagnostics();
            if !text.is_empty() {
                let _ = write!(out, "\nBackend {}\n{text}", backend.name());
            }
        }
        out
    }
}
