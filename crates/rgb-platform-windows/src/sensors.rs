//! What effects can follow besides time. Each sensor reads on a thread of its own, so the engine
//! never waits for Windows or a driver.

use crate::{nvml, sound};
use rgb_core::{Live, Sense, Sensor};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Starts following `sense`. It stops when the sensor is dropped.
pub fn open(sense: Sense) -> Box<dyn Sensor> {
    let shared = Arc::new(Shared::default());
    let theirs = shared.clone();
    let (name, body): (_, fn(&Shared)) = match sense {
        Sense::Sound => ("sound", sound::follow),
        Sense::GpuTemperature => ("temperature", nvml::follow),
    };
    let started = std::thread::Builder::new()
        .name(name.into())
        .stack_size(512 * 1024)
        .spawn(move || body(&theirs));
    if let Err(e) = started {
        shared.fail(format!("Windows did not start a thread: {e}"));
    }
    Box::new(Follower { sense, shared, shown: None, at: Instant::now() })
}

/// Where a sensor's thread leaves its latest readings.
#[derive(Default)]
pub(crate) struct Shared {
    latest: Mutex<Live>,
    ended: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Live> {
        self.latest.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(&self, live: Live) {
        *self.lock() = live;
    }

    pub fn fail(&self, problem: String) {
        self.set(Live { problem: Some(problem), ..Default::default() });
    }

    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    /// Waits, but not much longer than the sensor is in use.
    pub fn wait(&self, time: Duration) {
        let until = Instant::now() + time;
        while !self.has_ended() && Instant::now() < until {
            std::thread::sleep(time.min(Duration::from_millis(50)));
        }
    }
}

struct Follower {
    sense: Sense,
    shared: Arc<Shared>,
    /// The temperature shown last, which glides from one reading to the next.
    shown: Option<f32>,
    at: Instant,
}

impl Sensor for Follower {
    fn read(&mut self, live: &mut Live) {
        let latest = self.shared.lock().clone();
        let passed = std::mem::replace(&mut self.at, Instant::now()).elapsed().as_secs_f32();
        match self.sense {
            Sense::Sound => {
                (live.level, live.bass) = (latest.level, latest.bass);
                (live.middle, live.treble) = (latest.middle, latest.treble);
            }
            Sense::GpuTemperature => {
                self.shown = latest.gpu_temperature.map(|now| match self.shown {
                    Some(shown) => shown + (now - shown) * (1.0 - (-passed / 1.5).exp()),
                    None => now,
                });
                live.gpu_temperature = self.shown;
            }
        }
        if latest.problem.is_some() {
            live.problem = latest.problem;
        }
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        self.shared.ended.store(true, Ordering::Relaxed);
    }
}
