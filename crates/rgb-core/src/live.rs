//! What some effects follow besides time: the sound the PC plays, temperature and power.

use crate::Rgb;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// The latest readings. Loudness runs from 0 to 1, relative to the loudest of the last while.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    pub level: f32,
    pub bass: f32,
    pub middle: f32,
    pub treble: f32,
    /// How high the sound is, from 0 to 1. The middle is what has been usual for the last while.
    pub pitch: f32,
    /// Moves on with the sound and jumps ahead on beats. It runs from 0 to 1 and starts over.
    pub flow: f32,
    /// Degrees Celsius, once it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_temperature: Option<f32>,
    /// Watts, once they are known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_power: Option<f32>,
    /// What the main screen shows, from its left to its right side.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screen: Vec<Rgb>,
    /// The main colors on the cover of what is playing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cover: Vec<Rgb>,
    /// Why there are no readings, for people.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// Something that can be followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sense {
    Sound,
    GpuTemperature,
    CpuPower,
    Screen,
    /// The cover of what is playing.
    Cover,
}

/// Whose sound to follow.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "to", rename_all = "kebab-case")]
pub enum Listen {
    #[default]
    Everything,
    App(SoundApp),
}

/// An app that can play sound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundApp {
    /// Its program, such as `Spotify.exe`.
    pub file: String,
    /// What people call it.
    pub name: String,
}

/// Follows one [`Sense`] from when it is made until it is dropped. Neither may take long.
pub trait Sensor: Send {
    /// Fills in the readings it is responsible for.
    fn read(&mut self, live: &mut Live);
}

/// Turns sound into how loud it is overall and in three ranges, how high it is, and its beats. It
/// keeps no sound, only a few running averages.
pub struct Analyzer {
    bands: [Band; 4],
    height: Height,
    beats: Beats,
    /// Samples in 10 ms, and how many of them have been taken in.
    block: u32,
    filled: u32,
}

/// Finds out how high the sound is.
struct Height {
    /// Keeps out what the lower sample rate behind it cannot hold.
    guard: [Filter; 2],
    /// Each lets through a third of an octave, from low to high.
    tones: Vec<Filter>,
    sums: Vec<f32>,
    skipped: u32,
    /// The usual height and how far it strays from that, which `value` is relative to.
    usual: f32,
    spread: f32,
    value: f32,
}

/// Finds beats, and moves on with them.
struct Beats {
    /// The usual loudness of everything and of the bass, which a beat stands out from.
    usual: [f32; 2],
    /// Seconds since the last beat.
    since: f32,
    goal: f32,
    flow: f32,
}

struct Band {
    filters: Vec<Filter>,
    sum: f32,
    /// Of the last block alone, and with its fall slowed down.
    now: f32,
    loudness: f32,
    loudest: f32,
}

/// A second-order low-pass or high-pass filter.
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    state: [f32; 2],
}

/// Below this, about -50 dB, sound counts as silence and is not amplified.
const QUIET: f32 = 0.003;
/// A range this much below the whole is only what the filters let through from the others.
const FAINT: f32 = 0.06;
const BLOCK: f32 = 0.010;
/// Seconds to follow a rise, and a fall. The slow fall also keeps lights from flickering.
const RISE: f32 = 0.008;
const FALL: f32 = 0.180;
/// Seconds in which the memory of the loudest moment fades to a third.
const MEMORY: f32 = 12.0;

/// One in this many samples is enough for telling how high the sound is.
const SKIP: u32 = 4;
/// Heights are told apart from this frequency, in this many thirds of an octave: up to 3.2 kHz.
const LOWEST: f32 = 100.0;
const TONES: usize = 16;
/// How many times the usual loudness a beat has, and the shortest time between two.
const BEAT: f32 = 1.3;
const APART: f32 = 0.2;
/// How far a beat, and a second of loud sound, moves on.
const JUMP: f32 = 0.21;
const DRIFT: f32 = 0.08;

/// The part of the way to go in one block to follow a change within `seconds`.
fn toward(seconds: f32) -> f32 {
    1.0 - (-BLOCK / seconds).exp()
}

impl Analyzer {
    pub fn new(rate: u32) -> Self {
        let low = |f| Filter::new(rate, f, false);
        let high = |f| Filter::new(rate, f, true);
        let bands = [
            vec![],
            vec![low(150.0), low(150.0)],
            vec![high(150.0), high(150.0), low(2500.0), low(2500.0)],
            vec![high(2500.0), high(2500.0)],
        ];
        Analyzer {
            bands: bands.map(|filters| Band {
                filters,
                sum: 0.0,
                now: 0.0,
                loudness: 0.0,
                loudest: QUIET,
            }),
            height: Height::new(rate),
            beats: Beats { usual: [0.0; 2], since: 0.0, goal: 0.0, flow: 0.0 },
            block: ((rate as f32 * BLOCK) as u32).max(1),
            filled: 0,
        }
    }

    /// Takes in one sample, all channels mixed.
    pub fn push(&mut self, sample: f32) {
        let sample = if sample.is_finite() { sample.clamp(-4.0, 4.0) } else { 0.0 };
        for band in &mut self.bands {
            let y = band.filters.iter_mut().fold(sample, |x, f| f.run(x));
            band.sum += y * y;
        }
        self.height.push(sample);
        self.filled += 1;
        if self.filled == self.block {
            self.filled = 0;
            let count = self.block as f32;
            let [all, ranges @ ..] = &mut self.bands;
            all.step(count, QUIET);
            ranges.iter_mut().for_each(|b| b.step(count, all.loudest * FAINT));
            let level = all.loudness / all.loudest;
            self.height.step(all.now / all.loudest);
            self.beats.step([all, &ranges[0]], level);
        }
    }

    pub fn read(&self, live: &mut Live) {
        let [level, bass, middle, treble] = std::array::from_fn(|i| self.bands[i].value());
        (live.level, live.bass, live.middle, live.treble) = (level, bass, middle, treble);
        (live.pitch, live.flow) = (self.height.value, self.beats.flow.fract());
    }
}

impl Height {
    fn new(rate: u32) -> Self {
        let rate_kept = rate / SKIP;
        let tone = |i| Filter::tone(rate_kept, LOWEST * 2f32.powf(i as f32 / 3.0));
        Height {
            guard: std::array::from_fn(|_| Filter::new(rate, 3500.0, false)),
            tones: (0..TONES).map(tone).collect(),
            sums: vec![0.0; TONES],
            skipped: 0,
            usual: 0.5,
            spread: 0.1,
            value: 0.0,
        }
    }

    fn push(&mut self, sample: f32) {
        let sample = self.guard.iter_mut().fold(sample, |x, f| f.run(x));
        self.skipped += 1;
        if self.skipped == SKIP {
            self.skipped = 0;
            for (tone, sum) in self.tones.iter_mut().zip(&mut self.sums) {
                *sum += tone.run(sample).powi(2);
            }
        }
    }

    /// Closes a block. It stays where it is while there is little to hear.
    fn step(&mut self, level: f32) {
        let (mut total, mut sum) = (0.0, 0.0);
        for (i, power) in self.sums.iter_mut().enumerate() {
            // Music has less power the higher it is, which this makes up for. The square lets the
            // strongest notes decide.
            let weight = (std::mem::take(power) * 2f32.powf(i as f32 / 3.0)).powi(2);
            total += weight;
            sum += weight * i as f32;
        }
        if level < 0.05 || total <= f32::MIN_POSITIVE {
            return;
        }
        let height = sum / total / (TONES - 1) as f32;
        self.usual += (height - self.usual) * toward(8.0);
        let away = height - self.usual;
        self.spread += (away.abs() - self.spread) * toward(8.0);
        let value = (0.5 + away * 0.3 / self.spread.max(0.06)).clamp(0.0, 1.0);
        self.value += (value - self.value) * toward(0.06);
    }
}

impl Beats {
    fn step(&mut self, bands: [&Band; 2], level: f32) {
        self.since += BLOCK;
        let mut beat = false;
        for (usual, band) in self.usual.iter_mut().zip(bands) {
            if band.loudness > *usual * BEAT && band.loudness > band.loudest * 0.3 {
                beat = true;
                // What goes on sounding is the same beat.
                *usual = band.loudness;
            }
            *usual += (band.loudness - *usual) * toward(0.35);
        }
        if beat && self.since >= APART {
            self.since = 0.0;
            self.goal += JUMP;
        }
        self.goal += level * DRIFT * BLOCK;
        self.flow += (self.goal - self.flow) * toward(0.05);
        if self.flow >= 1.0 {
            self.flow -= 1.0;
            self.goal -= 1.0;
        }
    }
}

impl Band {
    /// Closes a block of `count` samples. Loudness below `floor` is not amplified.
    fn step(&mut self, count: f32, floor: f32) {
        let now = (self.sum / count).sqrt();
        (self.sum, self.now) = (0.0, now);
        let time = if now > self.loudness { RISE } else { FALL };
        self.loudness += (now - self.loudness) * toward(time);
        let remembered = self.loudest * (-BLOCK / MEMORY).exp();
        self.loudest = remembered.max(self.loudness).max(floor).max(QUIET);
    }

    fn value(&self) -> f32 {
        // A little contrast, so that beats stand out from what lies under them.
        (self.loudness / self.loudest).clamp(0.0, 1.0).powf(1.5)
    }
}

impl Filter {
    fn new(rate: u32, frequency: f32, high: bool) -> Self {
        let w = TAU * (frequency / rate as f32).min(0.45);
        let (sin, cos) = w.sin_cos();
        let alpha = sin * std::f32::consts::FRAC_1_SQRT_2;
        let middle = if high { -(1.0 + cos) } else { 1.0 - cos };
        let scale = 1.0 + alpha;
        Filter {
            b: [middle.abs() / 2.0, middle, middle.abs() / 2.0].map(|v| v / scale),
            a: [-2.0 * cos / scale, (1.0 - alpha) / scale],
            state: [0.0; 2],
        }
    }

    /// Lets through a third of an octave around a frequency.
    fn tone(rate: u32, frequency: f32) -> Self {
        let (sin, cos) = (TAU * frequency / rate as f32).sin_cos();
        let alpha = sin / (2.0 * 4.3);
        let scale = 1.0 + alpha;
        Filter {
            b: [alpha / scale, 0.0, -alpha / scale],
            a: [-2.0 * cos / scale, (1.0 - alpha) / scale],
            state: [0.0; 2],
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.state[0];
        self.state[0] = self.b[1] * x - self.a[0] * y + self.state[1];
        self.state[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn play(analyzer: &mut Analyzer, seconds: f32, frequency: f32, volume: f32) -> Live {
        for i in 0..(seconds * RATE as f32) as u32 {
            analyzer.push((TAU * frequency * (i as f32 / RATE as f32)).sin() * volume);
        }
        let mut live = Live::default();
        analyzer.read(&mut live);
        live
    }

    #[test]
    fn tones_show_in_their_own_range() {
        // All ranges first hear something equally loud, which is what they compare with.
        for (tone, expected) in [(60.0, 0), (700.0, 1), (8000.0, 2)] {
            let mut analyzer = Analyzer::new(RATE);
            for all in [60.0, 700.0, 8000.0] {
                play(&mut analyzer, 0.3, all, 0.5);
            }
            let live = play(&mut analyzer, 1.0, tone, 0.5);
            let ranges = [live.bass, live.middle, live.treble];
            for (i, v) in ranges.into_iter().enumerate() {
                assert!(if i == expected { v > 0.85 } else { v < 0.1 }, "{tone} Hz: {ranges:?}");
            }
            assert!(live.level > 0.85);
        }
    }

    #[test]
    fn a_tone_alone_does_not_leak_into_other_ranges() {
        let mut analyzer = Analyzer::new(RATE);
        play(&mut analyzer, 1.0, 60.0, 0.0);
        let live = play(&mut analyzer, 1.0, 60.0, 0.5);
        assert!(live.bass > 0.9 && live.middle < 0.5 && live.treble < 0.05, "{live:?}");
    }

    #[test]
    fn pitch_follows_the_notes() {
        let mut analyzer = Analyzer::new(RATE);
        let mut last = [0.0; 3];
        for _ in 0..4 {
            last = [220.0, 440.0, 880.0].map(|f| play(&mut analyzer, 0.4, f, 0.3).pitch);
        }
        assert!(last[0] < 0.35 && last[2] > 0.65, "{last:?}");
        assert!(last[0] + 0.15 < last[1] && last[1] + 0.15 < last[2], "{last:?}");
        // Louder bass under it does not hide the tune, and silence does not change it.
        let before = play(&mut analyzer, 0.4, 880.0, 0.3).pitch;
        assert!((play(&mut analyzer, 1.0, 880.0, 0.0).pitch - before).abs() < 0.2);
    }

    #[test]
    fn beats_move_on_and_a_steady_tone_hardly_does() {
        // How far it gets in four seconds, counting whole rounds.
        let travel = |on: f32, off: f32| {
            let mut analyzer = Analyzer::new(RATE);
            let (mut sum, mut last) = (0.0, 0.0);
            let mut follow = |live: Live| {
                sum += (live.flow - last).rem_euclid(1.0);
                last = live.flow;
            };
            for _ in 0..(4.0 / (on + off)) as u32 {
                follow(play(&mut analyzer, on, 60.0, 0.5));
                if off > 0.0 {
                    follow(play(&mut analyzer, off, 60.0, 0.0));
                }
            }
            sum
        };
        let (beats, steady) = (travel(0.1, 0.4), travel(0.5, 0.0));
        assert!((1.6..2.2).contains(&beats), "eight beats: {beats}");
        assert!(steady < 0.6, "one beginning and the drift: {steady}");
        assert_eq!(play(&mut Analyzer::new(RATE), 2.0, 60.0, 0.0).flow, 0.0);
    }

    #[test]
    fn quiet_music_moves_the_lights_as_much_as_loud_music() {
        let hit = |volume| {
            let mut analyzer = Analyzer::new(RATE);
            let peak = play(&mut analyzer, 0.2, 60.0, volume).bass;
            (peak, play(&mut analyzer, 0.4, 60.0, 0.0).bass)
        };
        for volume in [0.02, 0.9] {
            let (peak, after) = hit(volume);
            assert!(peak > 0.9 && after < 0.1, "{volume}: {peak} then {after}");
        }
    }

    #[test]
    fn silence_and_noise_floor_stay_dark() {
        let mut analyzer = Analyzer::new(RATE);
        assert_eq!(play(&mut analyzer, 1.0, 60.0, 0.0), Live::default());
        assert!(play(&mut analyzer, 1.0, 60.0, 0.0005).bass < 0.05);
        [f32::NAN, f32::INFINITY, -1e30].iter().for_each(|s| analyzer.push(*s));
        let live = play(&mut analyzer, 3.0, 60.0, 0.0);
        assert!(live.level.is_finite() && live.level < 0.01);
    }
}
