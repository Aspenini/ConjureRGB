//! The live preview.
//!
//! It runs the same effect engine as the background engine, kept in step with the engine's
//! clock, on its own thread. Frames go to Rune as live values, so the view is not rebuilt.

use crate::theme::LAMP;
use rgb_core::config::DevicePrefs;
use rgb_core::{Live, Rgb, Zone};
use rgb_effects::{Clock, Correction, Layout, Player};
use rune::{Color, LiveShape, Pixels, Shape};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Points between lamps on the stage, and a lamp's diameter.
const PITCH: f32 = 20.0;
const LAMP_SIZE: f32 = 9.0;
/// Resolution of the glow behind the lamps; the GPU stretches it smoothly.
const GLOW: (u32, u32) = (48, 10);
const FRAME: Duration = Duration::from_micros(16_667);
/// The largest clock difference to the engine that is left alone.
const DRIFT: f64 = 0.12;

#[derive(Clone)]
pub struct Preview {
    pub lamps: LiveShape,
    pub glow: Pixels,
    /// The selected device's LEDs.
    pub device: LiveShape,
    shared: Arc<(Mutex<Scene>, Condvar)>,
}

struct Scene {
    player: Option<Player>,
    /// The engine's latest readings, for effects that follow them.
    live: Option<Live>,
    clock: Clock,
    correction: Correction,
    size: (f32, f32),
    device: Option<DeviceScene>,
    stage_shown: bool,
    window_shown: bool,
    stale: bool,
}

struct DeviceScene {
    layout: Layout,
    correction: Correction,
    /// Where each LED is drawn, in points.
    places: Vec<[f32; 2]>,
    lamp: f32,
}

impl Preview {
    pub fn new() -> Self {
        let scene = Scene {
            player: None,
            live: None,
            clock: Clock::new(Instant::now(), 0.0, 1.0),
            correction: Correction::new(&DevicePrefs::default(), 1.0),
            size: (0.0, 0.0),
            device: None,
            stage_shown: true,
            window_shown: true,
            stale: true,
        };
        Preview {
            lamps: LiveShape::new(Shape::new()),
            glow: Pixels::new(),
            device: LiveShape::new(Shape::new()),
            shared: Arc::new((Mutex::new(scene), Condvar::new())),
        }
    }

    /// Starts drawing. Without this, frames are drawn only by [`Preview::draw_at`].
    pub fn start(&self) {
        let preview = self.clone();
        let _ = std::thread::Builder::new()
            .name("preview".into())
            .stack_size(512 * 1024)
            .spawn(move || preview.run());
    }

    fn lock(&self) -> MutexGuard<'_, Scene> {
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self, f: impl FnOnce(&mut Scene)) {
        let mut scene = self.lock();
        f(&mut scene);
        scene.stale = true;
        self.shared.1.notify_one();
    }

    pub fn set_effect(&self, document: &rexf::Document, values: &rexf::Values, reverse: bool) {
        let player = Player::new(document, values, reverse).ok();
        self.change(|s| s.player = player);
    }

    pub fn set_brightness(&self, brightness: f64) {
        // Lamps on a screen look much darker than LEDs at the same value.
        let shown = brightness.sqrt();
        self.change(|s| s.correction = Correction::new(&DevicePrefs::default(), shown));
    }

    /// Follows the engine's clock, ignoring differences too small to see.
    pub fn sync(&self, time: f64, rate: f64) {
        let now = Instant::now();
        let mut scene = self.lock();
        let drifted = (scene.clock.time(now) - time).abs() > DRIFT;
        if drifted || scene.clock.is_running() != (rate != 0.0) {
            scene.clock = Clock::new(now, time, rate);
        } else {
            scene.clock.set_rate(now, rate);
        }
        scene.stale = true;
        self.shared.1.notify_one();
    }

    pub fn set_live(&self, live: Option<Live>) {
        if self.lock().live != live {
            self.change(|s| s.live = live);
        }
    }

    pub fn restart(&self) {
        self.change(|s| s.clock.restart(Instant::now()));
    }

    pub fn set_size(&self, width: f32, height: f32) {
        if self.lock().size != (width, height) {
            self.change(|s| s.size = (width, height));
        }
    }

    pub fn show_stage(&self, shown: bool) {
        self.change(|s| s.stage_shown = shown);
    }

    pub fn set_window_shown(&self, shown: bool) {
        if self.lock().window_shown != shown {
            self.change(|s| s.window_shown = shown);
        }
    }

    /// Shows one device's LEDs in a `width` by `height` area, or none.
    pub fn set_device(&self, device: Option<(&[Zone], &DevicePrefs, f32, f32)>) {
        let device = device.map(|(zones, prefs, width, height)| {
            let layout = Layout::new(zones, prefs);
            let (places, lamp) = arrange(zones, prefs, width, height);
            // Channel order is for the hardware; the preview shows the colour that results.
            let seen = DevicePrefs { order: Default::default(), ..prefs.clone() };
            DeviceScene { layout, correction: Correction::new(&seen, 1.0), places, lamp }
        });
        self.change(|s| s.device = device);
    }

    /// Draws one moment, for snapshots and tests.
    #[cfg(any(test, feature = "scenes"))]
    pub fn draw_at(&self, time: f64) {
        self.draw(&mut self.lock(), time);
    }

    fn run(&self) {
        let mut deadline = Instant::now();
        let mut scene = self.lock();
        loop {
            let now = Instant::now();
            let time = scene.clock.time(now);
            let wanted = scene.window_shown && (scene.stage_shown || scene.device.is_some());
            // Effects that follow readings move when those do, and otherwise only by themselves.
            let moving = scene.clock.is_running()
                && scene.player.as_ref().is_some_and(|p| p.moves_after(time));
            if !wanted || !(moving || scene.stale) {
                scene = self.shared.1.wait(scene).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            scene.stale = false;
            self.draw(&mut scene, time);
            drop(scene);
            deadline = (deadline + FRAME).max(now);
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            scene = self.lock();
        }
    }

    fn draw(&self, scene: &mut Scene, time: f64) {
        let Some(player) = scene.player.as_mut() else { return };
        player.set_live(scene.live.as_ref());
        player.set_time(time);
        let sampler = player.sampler();
        if scene.stage_shown && scene.size.0 > 0.0 {
            let (width, height) = scene.size;
            let (columns, rows) = ((width / PITCH) as usize, (height / PITCH) as usize);
            let (left, top) = (
                (width - (columns.max(1) - 1) as f32 * PITCH) / 2.0,
                (height - (rows.max(1) - 1) as f32 * PITCH) / 2.0,
            );
            let correction = &scene.correction;
            let position = |i: usize, n: usize| (i as f64 + 0.5) / n as f64;
            self.lamps.update(|mut shape| {
                for row in 0..rows {
                    for column in 0..columns {
                        let (u, v) = (position(column, columns), position(row, rows));
                        let color = lit(correction.apply(sampler.rgb8(u, v)));
                        let (x, y) = (left + column as f32 * PITCH, top + row as f32 * PITCH);
                        shape = lamp(shape, x, y, LAMP_SIZE, color);
                    }
                }
                shape
            });
            let mut glow = Vec::with_capacity((GLOW.0 * GLOW.1 * 4) as usize);
            for y in 0..GLOW.1 {
                for x in 0..GLOW.0 {
                    let at = (
                        position(x as usize, GLOW.0 as usize),
                        position(y as usize, GLOW.1 as usize),
                    );
                    let c = correction.apply(sampler.rgb8(at.0, at.1));
                    glow.extend([c.r, c.g, c.b, 255]);
                }
            }
            self.glow.set(GLOW.0, GLOW.1, glow);
        }
        if let Some(device) = &scene.device {
            let mut colors = Vec::new();
            device.layout.render(sampler, &device.correction, &mut colors);
            self.device.update(|shape| {
                device.places.iter().zip(&colors).fold(shape, |shape, (p, c)| {
                    let color = lit(*c);
                    let halo = device.lamp * 2.2;
                    let r = [p[0] - halo / 2.0, p[1] - halo / 2.0, halo, halo];
                    let soft = Color::srgb_u8(color[0], color[1], color[2]).alpha(0.22);
                    lamp(shape.rounded_rect(r, halo / 2.0, soft), p[0], p[1], device.lamp, color)
                })
            });
        }
    }
}

/// A lamp's colour over the grey of an unlit one.
fn lit(c: Rgb) -> [u8; 3] {
    [c.r.max(LAMP[0]), c.g.max(LAMP[1]), c.b.max(LAMP[2])]
}

fn lamp(shape: Shape, x: f32, y: f32, size: f32, [r, g, b]: [u8; 3]) -> Shape {
    let half = size / 2.0;
    shape.rounded_rect([x - half, y - half, size, size], half, Color::srgb_u8(r, g, b))
}

/// Lays a device's zones out one row each, keeping the order they are lit in.
fn arrange(zones: &[Zone], prefs: &DevicePrefs, width: f32, height: f32) -> (Vec<[f32; 2]>, f32) {
    let count = |z: &Zone| {
        let chosen = prefs.zones.get(&z.id).and_then(|p| p.leds);
        match (z.resizable_to, chosen) {
            (Some(max), Some(n)) => n.min(max),
            _ => z.leds.len(),
        }
    };
    let longest = zones.iter().map(count).max().unwrap_or(0).max(1) as f32;
    let row = height / zones.len().max(1) as f32;
    let pitch = (width / longest).min(row).min(34.0);
    let mut places = Vec::new();
    for (i, zone) in zones.iter().enumerate() {
        let n = count(zone);
        let left = (width - (n.max(1) - 1) as f32 * pitch) / 2.0;
        let y = (i as f32 + 0.5) * row;
        places.extend((0..n).map(|j| [left + j as f32 * pitch, y]));
    }
    (places, (pitch * 0.46).clamp(3.0, 14.0))
}

/// A small still picture of an effect. Effects that are one colour everywhere are drawn with
/// time running from left to right instead, or what they follow rising, so the picture shows what
/// they do.
pub fn swatch(document: &rexf::Document, values: &rexf::Values) -> Pixels {
    const SIZE: (u32, u32) = (24, 12);
    let Ok(mut player) = Player::new(document, values, false) else { return Pixels::new() };
    let moment = document.duration * 0.3;
    player.set_time(moment);
    let still = |x: f64, y: f64, p: &Player| p.sampler().rgb8(x, y);
    let first = still(0.05, 0.05, &player);
    let uniform =
        [(0.3, 0.5), (0.6, 0.2), (0.95, 0.95)].iter().all(|(x, y)| still(*x, *y, &player) == first);
    let mut pixels = Vec::with_capacity((SIZE.0 * SIZE.1 * 4) as usize);
    for y in 0..SIZE.1 {
        for x in 0..SIZE.0 {
            let (u, v) = ((f64::from(x) + 0.5) / 24.0, (f64::from(y) + 0.5) / 12.0);
            if uniform {
                player.set_share(u);
                player.set_time(u * document.duration);
            }
            let [r, g, b] = still(u, v, &player);
            pixels.extend([r, g, b, 255]);
        }
    }
    Pixels::from_rgba(SIZE.0, SIZE.1, pixels)
}
