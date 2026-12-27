//! The thread that owns one opened device.

use rgb_core::{Control, DeviceError, ExitAction, Open, Rgb, Zone};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub enum Event {
    Opened(Option<Vec<Zone>>),
    Failed(DeviceError),
    /// Control was given up as asked; the message says if the last action did not work.
    Finished(Option<String>),
}

#[derive(Default)]
struct Slot {
    frame: Vec<Rgb>,
    zones: Vec<usize>,
    fresh: bool,
    finish: Option<ExitAction>,
    writes: u64,
}

#[derive(Default)]
struct Mailbox {
    slot: Mutex<Slot>,
    ready: Condvar,
}

impl Mailbox {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Worker {
    mailbox: Arc<Mailbox>,
    thread: JoinHandle<()>,
}

impl Worker {
    /// Opens the device on a new thread. `previous` still holds the same device and is waited
    /// for first, so a device never has two owners.
    pub fn start(
        open: Arc<dyn Open>,
        max_fps: f32,
        previous: Option<Worker>,
        report: impl Fn(Event) + Send + 'static,
    ) -> std::io::Result<Self> {
        let mailbox = Arc::new(Mailbox::default());
        let inbox = mailbox.clone();
        let thread = std::thread::Builder::new()
            .name("device".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                if let Some(previous) = previous {
                    let _ = previous.thread.join();
                }
                // A fault in one driver must not take the other devices down.
                let result =
                    catch_unwind(AssertUnwindSafe(|| run(&*open, max_fps, &inbox, &report)));
                report(result.unwrap_or_else(|_| {
                    Event::Failed(DeviceError::Unexpected("the driver stopped working".into()))
                }));
            })?;
        Ok(Worker { mailbox, thread })
    }

    /// Hands over the newest frame, replacing one the device has not taken yet.
    pub fn show(&self, frame: &[Rgb], zones: &[usize]) {
        let mut slot = self.mailbox.lock();
        slot.frame.clear();
        slot.frame.extend_from_slice(frame);
        slot.zones.clear();
        slot.zones.extend_from_slice(zones);
        slot.fresh = true;
        self.mailbox.ready.notify_one();
    }

    /// Asks the device to be given up. The thread ends by itself.
    pub fn finish(&self, action: ExitAction) {
        self.mailbox.lock().finish = Some(action);
        self.mailbox.ready.notify_one();
    }

    pub fn is_done(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn writes(&self) -> u64 {
        self.mailbox.lock().writes
    }
}

fn run(open: &dyn Open, max_fps: f32, inbox: &Mailbox, report: &dyn Fn(Event)) -> Event {
    if inbox.lock().finish.is_some() {
        return Event::Finished(None);
    }
    let mut control: Box<dyn Control> = match open.open() {
        Ok(opened) => {
            report(Event::Opened(opened.zones));
            opened.control
        }
        Err(e) => return Event::Failed(e),
    };
    let interval = Duration::from_secs_f32(1.0 / max_fps.clamp(1.0, 240.0));
    let mut next = Instant::now();
    let (mut frame, mut zones) = (Vec::new(), Vec::new());
    loop {
        let mut slot = inbox.lock();
        let action = loop {
            if let Some(action) = slot.finish.take() {
                break Some(action);
            }
            if slot.fresh {
                let now = Instant::now();
                if now >= next {
                    slot.fresh = false;
                    slot.writes += 1;
                    std::mem::swap(&mut slot.frame, &mut frame);
                    std::mem::swap(&mut slot.zones, &mut zones);
                    break None;
                }
                let wait = next - now;
                slot = inbox.ready.wait_timeout(slot, wait).unwrap_or_else(|e| e.into_inner()).0;
            } else {
                slot = inbox.ready.wait(slot).unwrap_or_else(|e| e.into_inner());
            }
        };
        drop(slot);
        match action {
            Some(action) => {
                return Event::Finished(control.finish(action).err().map(|e| e.to_string()));
            }
            None => {
                next = Instant::now() + interval;
                if let Err(e) = control.apply(&frame, &zones) {
                    return Event::Failed(e);
                }
            }
        }
    }
}
