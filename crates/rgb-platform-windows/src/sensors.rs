//! What effects can follow besides time. Each sensor reads on a thread of its own, so the engine
//! never waits for Windows or a driver.

use crate::{cover, nvml, power, screen, sound};
use rgb_core::{Listen, Live, Rgb, Sense, Sensor};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Starts following `sense`, for sound and covers those of `listen`. It stops when the sensor is dropped.
pub fn open(sense: Sense, listen: &Listen) -> Box<dyn Sensor> {
    let shared = Arc::new(Shared::default());
    let theirs = shared.clone();
    let listen = listen.clone();
    let (name, body): (_, fn(&Shared, &Listen)) = match sense {
        Sense::Sound => ("sound", sound::follow),
        Sense::GpuTemperature => ("temperature", |shared, _| nvml::follow(shared)),
        Sense::CpuPower => ("power", |shared, _| power::follow(shared)),
        Sense::Screen => ("screen", |shared, _| screen::follow(shared)),
        Sense::Cover => ("cover", cover::follow),
    };
    let started = std::thread::Builder::new()
        .name(name.into())
        .stack_size(512 * 1024)
        .spawn(move || body(&theirs, &listen));
    if let Err(e) = started {
        shared.fail(format!("Windows did not start a thread: {e}"));
    }
    Box::new(Follower { sense, shared, shown: None, colors: Vec::new(), at: Instant::now() })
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
    /// The temperature or power shown last, which glides from one reading to the next.
    shown: Option<f32>,
    /// The colors shown last, which glide too.
    colors: Vec<[f32; 3]>,
    at: Instant,
}

impl Sensor for Follower {
    fn read(&mut self, live: &mut Live) {
        let latest = self.shared.lock().clone();
        let passed = std::mem::replace(&mut self.at, Instant::now()).elapsed().as_secs_f32();
        let mut glide = |now: Option<f32>, seconds: f32| {
            self.shown = now.map(|now| match self.shown {
                Some(shown) => shown + (now - shown) * (1.0 - (-passed / seconds).exp()),
                None => now,
            });
            self.shown
        };
        let colors = &mut self.colors;
        let mut blend = |now: &[Rgb], seconds: f32| -> Vec<Rgb> {
            let goal = now.iter().map(|c| [c.r, c.g, c.b].map(f32::from));
            if colors.len() == now.len() {
                let part = 1.0 - (-passed / seconds).exp();
                for (shown, goal) in colors.iter_mut().zip(goal) {
                    shown.iter_mut().zip(goal).for_each(|(s, g)| *s += (g - *s) * part);
                }
            } else {
                *colors = goal.collect();
            }
            colors.iter().map(|c| c.map(|v| v.round() as u8).into()).collect()
        };
        match self.sense {
            Sense::Screen => live.screen = blend(&latest.screen, 0.12),
            Sense::Cover => live.cover = blend(&latest.cover, 0.6),
            Sense::Sound => {
                (live.level, live.bass) = (latest.level, latest.bass);
                (live.middle, live.treble) = (latest.middle, latest.treble);
                (live.pitch, live.flow) = (latest.pitch, latest.flow);
            }
            Sense::GpuTemperature => live.gpu_temperature = glide(latest.gpu_temperature, 1.5),
            Sense::CpuPower => live.cpu_power = glide(latest.cpu_power, 0.3),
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
