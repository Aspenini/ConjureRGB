//! The connection to the engine. It lives on its own thread, so the window never waits for the
//! engine, and the engine never waits for the window.

use crate::state::{Colors, State};
use rgb_core::hardware::Hardware;
use rgb_core::ipc::{EffectEntry, Request, Response, Status};
use rgb_core::{Paths, SoundApp};
use rgb_devices::recording;
use rgb_effects::main_colors;
use rgb_platform_windows::update::{self, Release};
use rgb_platform_windows::{Client, aura, picture, start_engine};
use rune::AppHandle;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);
/// While an effect follows sound or a temperature, so that the preview can too.
const POLL_LIVE: Duration = Duration::from_millis(40);
const RECONNECT: Duration = Duration::from_millis(1000);

pub enum Message {
    /// A request, and its number in the order the window made them.
    Send(u64, Request),
    /// Start the engine if it is not running.
    Start,
    /// Send this last request, answer, and end.
    Finish(Option<Request>, Sender<()>),
}

#[derive(Clone)]
pub struct Link {
    worker: Sender<Message>,
    app: AppHandle<State>,
}

/// What the engine said, for [`State::hear`].
pub enum News {
    Status {
        status: Box<Status>,
        seen: u64,
    },
    Effects(Vec<EffectEntry>),
    Imported {
        effect: String,
        warnings: Vec<String>,
    },
    Report(String),
    SoundApps(Vec<SoundApp>),
    /// The main colors of a picture, for an effect.
    Picture {
        effect: String,
        target: Colors,
        colors: Result<Vec<rexf::Color>, String>,
    },
    /// Windows was asked to let this user close ASUS's lighting service, or no longer.
    AuraAllowed {
        on: bool,
        result: Result<(), String>,
    },
    /// What this PC says about its hardware.
    Hardware(Result<Box<Hardware>, String>),
    /// A hardware report was written, or why not.
    ReportSaved(Result<(), String>),
    /// The newer version, if there is one. `asked` if the user wanted to know.
    Update {
        asked: bool,
        result: Result<Option<Release>, String>,
    },
    /// How much of the installer is there, in percent.
    UpdateLoaded(u8),
    /// The installer is running and waits for this window to close, or why not.
    UpdateStarted(Result<(), String>),
    Problem(String),
    Lost(String),
}

impl Link {
    pub fn start(app: AppHandle<State>) -> Self {
        let (worker, inbox) = channel();
        let handle = app.clone();
        let _ = std::thread::Builder::new()
            .name("engine link".into())
            .stack_size(512 * 1024)
            .spawn(move || Worker { app, seen: 0, effects: None, live: false }.run(&inbox));
        Link { worker, app: handle }
    }

    pub fn send(&self, message: Message) {
        let _ = self.worker.send(message);
    }

    /// Finds between `least` and `most` colors in a picture, on a thread of its own, as a large
    /// one takes a while.
    pub fn read_picture(
        &self,
        path: PathBuf,
        effect: String,
        target: Colors,
        (least, most): (usize, usize),
    ) {
        let app = self.app.clone();
        std::thread::spawn(move || {
            let colors = picture::read(&path).map(|p| main_colors(&p, least, most));
            let news = News::Picture { effect, target, colors };
            app.update_if(move |s, tx| s.hear(news, tx));
        });
    }

    /// Asks for permission to close ASUS's lighting service, or gives it back. On a thread of its
    /// own, as Windows asks the user.
    pub fn allow_aura(&self, on: bool) {
        let app = self.app.clone();
        std::thread::spawn(move || {
            let news = News::AuraAllowed { on, result: aura::allow(on) };
            app.update_if(move |s, tx| s.hear(news, tx));
        });
    }

    /// Lists the hardware, without asking the devices anything.
    pub fn look_at_hardware(&self) {
        let app = self.app.clone();
        std::thread::spawn(move || {
            let news = News::Hardware(hardware(false));
            app.update_if(move |s, tx| s.hear(news, tx));
        });
    }

    /// Writes a hardware report. On a thread of its own, as devices may take seconds to answer.
    pub fn save_report(&self, path: PathBuf, draft: Draft) {
        let app = self.app.clone();
        std::thread::spawn(move || {
            let write = || {
                let mut report = hardware(draft.ask)?;
                let about: Vec<&str> = draft.about.iter().map(String::as_str).collect();
                let file = draft.recording.as_deref();
                recording::complete(&mut report, &about, Some(&draft.note), file)?;
                std::fs::write(&path, report.to_json()).map_err(|e| e.to_string())
            };
            let news = News::ReportSaved(write());
            app.update_if(move |s, tx| s.hear(news, tx));
        });
    }

    /// Looks for a newer version.
    pub fn check_update(&self, asked: bool) {
        let app = self.app.clone();
        std::thread::spawn(move || {
            let news = News::Update { asked, result: update::check() };
            app.update_if(move |s, tx| s.hear(news, tx));
        });
    }

    pub fn install_update(&self, release: Release) {
        let app = self.app.clone();
        std::thread::spawn(move || {
            let mut shown = 0;
            let started = update::install(&release, |percent| {
                if percent != shown {
                    shown = percent;
                    app.update_if(move |s, tx| s.hear(News::UpdateLoaded(percent), tx));
                }
            });
            app.update_if(move |s, tx| s.hear(News::UpdateStarted(started), tx));
        });
    }

    /// Delivers everything sent so far, then `last`. Bounded, as the window is waiting to close.
    pub fn finish(&self, last: Option<Request>) {
        let (done, wait) = channel();
        self.send(Message::Finish(last, done));
        let _ = wait.recv_timeout(Duration::from_secs(2));
    }
}

/// What the user chose for a hardware report.
pub struct Draft {
    pub about: Vec<String>,
    pub note: String,
    pub ask: bool,
    pub recording: Option<PathBuf>,
}

/// Uses a connection of its own, so that the window's stays free meanwhile.
fn hardware(ask: bool) -> Result<Box<Hardware>, String> {
    let text = |e: std::io::Error| format!("the engine did not answer: {e}");
    let mut client = Client::connect(&Paths::discover()?).map_err(text)?;
    match client.request(&Request::Hardware { ask }).map_err(text)? {
        Response::Hardware { report } => Ok(report),
        Response::Error { message } => Err(message),
        _ => Err("the engine gave an unexpected answer".into()),
    }
}

struct Worker {
    app: AppHandle<State>,
    /// Number of the last request that was carried out.
    seen: u64,
    /// Revision of the effect list the window has.
    effects: Option<u64>,
    /// Whether the engine follows something.
    live: bool,
}

impl Worker {
    fn tell(&self, news: News) {
        self.app.update_if(move |s, tx| s.hear(news, tx));
    }

    fn run(&mut self, inbox: &Receiver<Message>) {
        let mut start = true;
        let mut client: Option<Client> = None;
        let mut next = Instant::now();
        loop {
            if client.is_none() && Instant::now() >= next {
                client = self.connect(std::mem::take(&mut start));
                next = Instant::now() + if client.is_some() { Duration::ZERO } else { RECONNECT };
            }
            let mut waiting =
                match inbox.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(first) => vec![first],
                    Err(RecvTimeoutError::Timeout) => Vec::new(),
                    Err(RecvTimeoutError::Disconnected) => return,
                };
            waiting.extend(inbox.try_iter());
            for message in coalesce(waiting) {
                match message {
                    Message::Send(number, request) => {
                        self.seen = number;
                        match client.as_mut().map(|c| c.request(&request)) {
                            Some(Ok(response)) => self.answer(response),
                            Some(Err(_)) => client = None,
                            None => {}
                        }
                    }
                    Message::Start => {
                        start = true;
                        next = Instant::now();
                    }
                    Message::Finish(last, done) => {
                        if let (Some(client), Some(request)) = (client.as_mut(), last) {
                            let _ = client.request(&request);
                        }
                        let _ = done.send(());
                        return;
                    }
                }
            }
            if let Some(connected) = client.as_mut() {
                match self.refresh(connected) {
                    Ok(()) => {
                        next = Instant::now() + if self.live { POLL_LIVE } else { POLL };
                    }
                    Err(_) => {
                        client = None;
                        next = Instant::now() + RECONNECT;
                        self.tell(News::Lost("The engine stopped.".into()));
                    }
                }
            }
        }
    }

    fn connect(&mut self, start: bool) -> Option<Client> {
        let result = Paths::discover().map_err(std::io::Error::other).and_then(|paths| {
            if start { start_engine(&paths, &[]) } else { Client::connect(&paths) }
        });
        match result {
            Ok(client) => {
                self.effects = None;
                Some(client)
            }
            Err(e) => {
                if start {
                    self.tell(News::Lost(format!("The engine could not be started: {e}")));
                }
                None
            }
        }
    }

    fn refresh(&mut self, client: &mut Client) -> std::io::Result<()> {
        let unexpected = || std::io::Error::other("unexpected answer");
        let Response::Status(status) = client.request(&Request::Status)? else {
            return Err(unexpected());
        };
        if self.effects != Some(status.effects_revision) {
            let Response::Effects { effects } = client.request(&Request::Effects)? else {
                return Err(unexpected());
            };
            self.effects = Some(status.effects_revision);
            self.tell(News::Effects(effects));
        }
        self.live = status.live.is_some();
        self.tell(News::Status { status, seen: self.seen });
        Ok(())
    }

    fn answer(&self, response: Response) {
        match response {
            Response::Error { message } => self.tell(News::Problem(message)),
            Response::Imported { effect, warnings } => {
                self.tell(News::Imported { effect, warnings });
            }
            Response::Diagnostics { report } => self.tell(News::Report(report)),
            Response::SoundApps { apps } => self.tell(News::SoundApps(apps)),
            _ => {}
        }
    }
}

/// Drops requests that the next one makes pointless, as while a slider is dragged.
fn coalesce(messages: Vec<Message>) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::with_capacity(messages.len());
    for message in messages {
        if let (Some(Message::Send(_, old)), Message::Send(_, new)) = (out.last(), &message)
            && replaces(new, old)
        {
            out.pop();
        }
        out.push(message);
    }
    out
}

fn replaces(new: &Request, old: &Request) -> bool {
    match (new, old) {
        (Request::SetLighting { change: n }, Request::SetLighting { change: o }) => {
            // Most of these belong to the selected effect, so they do not outlive a new one.
            o.effect.is_none()
                && n.effect.is_none()
                && (o.speed.is_none() || n.speed.is_some())
                && (o.brightness.is_none() || n.brightness.is_some())
                && (o.reverse.is_none() || n.reverse.is_some())
                && (o.paused.is_none() || n.paused.is_some())
                && (o.listen.is_none() || n.listen.is_some())
        }
        (
            Request::SetParameter { effect: ne, parameter: np, .. },
            Request::SetParameter { effect: oe, parameter: op, .. },
        ) => ne == oe && np == op,
        (Request::EditEffect { effect: n, .. }, Request::EditEffect { effect: o, .. }) => n == o,
        (Request::SetDevicePrefs { device: n, .. }, Request::SetDevicePrefs { device: o, .. }) => {
            n == o
        }
        (Request::ShowLed { device: n, .. }, Request::ShowLed { device: o, .. }) => n == o,
        (Request::SetSettings { .. }, Request::SetSettings { .. }) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgb_core::Listen;
    use rgb_core::ipc::LightingChange;

    #[test]
    fn only_superseded_requests_are_dropped() {
        let speed = |v| Request::SetLighting {
            change: LightingChange { speed: Some(v), ..Default::default() },
        };
        let level = |v| Request::SetLighting {
            change: LightingChange { brightness: Some(v), ..Default::default() },
        };
        let other = |effect: &str| Request::SetLighting {
            change: LightingChange { effect: Some(effect.into()), ..Default::default() },
        };
        let listen = Request::SetLighting {
            change: LightingChange { listen: Some(Listen::Everything), ..Default::default() },
        };
        let requests = [
            speed(1.0),
            speed(2.0),
            speed(3.0),
            level(0.5),
            speed(4.0),
            other("a"),
            speed(5.0),
            listen,
            level(0.7),
            Request::Rescan,
        ];
        let messages = requests.into_iter().zip(1..).map(|(r, n)| Message::Send(n, r)).collect();
        let kept: Vec<u64> = coalesce(messages)
            .iter()
            .map(|m| if let Message::Send(n, _) = m { *n } else { 0 })
            .collect();
        assert_eq!(kept, [3, 4, 5, 6, 7, 8, 9, 10]);
    }
}
