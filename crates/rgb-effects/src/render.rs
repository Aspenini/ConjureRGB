//! From an effect to the bytes a device is sent.

use rexf::Sampler;
use rgb_core::config::DevicePrefs;
use rgb_core::{Rgb, Zone, spread};

/// A device's LEDs placed on the effect canvas, with its zone preferences applied.
#[derive(Debug, Clone, Default)]
pub struct Layout {
    /// `None` for LEDs in a zone that is switched off: they stay dark.
    leds: Vec<Option<[f32; 2]>>,
    zones: Vec<usize>,
}

impl Layout {
    pub fn new(zones: &[Zone], prefs: &DevicePrefs) -> Self {
        let mut leds = Vec::new();
        let mut lengths = Vec::with_capacity(zones.len());
        for zone in zones {
            let zone_prefs = prefs.zones.get(&zone.id).cloned().unwrap_or_default();
            let count = prefs.leds(zone);
            let resized = (count != zone.leds.len())
                .then(|| spread(count, zone.leds.first().map_or(0.5, |p| p[1])));
            let positions = resized.as_ref().unwrap_or(&zone.leds);
            lengths.push(positions.len());
            let place = |p: &[f32; 2]| zone_prefs.enabled.then_some(*p);
            if zone_prefs.reversed {
                leds.extend(positions.iter().rev().map(place));
            } else {
                leds.extend(positions.iter().map(place));
            }
        }
        Layout { leds, zones: lengths }
    }

    /// The number of LEDs in each zone.
    pub fn zones(&self) -> &[usize] {
        &self.zones
    }

    pub fn len(&self) -> usize {
        self.leds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.leds.is_empty()
    }

    /// Fills `out` with one colour per LED at the sampler's current time. Allocates only when a
    /// device has grown since the last call.
    pub fn render(&self, sampler: &Sampler, correction: &Correction, out: &mut Vec<Rgb>) {
        out.clear();
        out.extend(self.leds.iter().map(|led| match led {
            Some([x, y]) => correction.apply(sampler.rgb8(f64::from(*x), f64::from(*y))),
            None => Rgb::BLACK,
        }));
    }

    /// Every lit LED in one colour, with a gentle wave of brightness running along them. That
    /// keeps a device busy as an effect does, which a still colour would not.
    pub fn wave(&self, color: Rgb, time: f64, correction: &Correction, out: &mut Vec<Rgb>) {
        const LEDS: f64 = 12.0;
        const SECONDS: f64 = 2.0;
        out.clear();
        out.extend(self.leds.iter().enumerate().map(|(i, led)| {
            let turn = (time / SECONDS - i as f64 / LEDS) * std::f64::consts::TAU;
            let level = 0.7 + 0.3 * turn.cos();
            let dim = |v: u8| (f64::from(v) * level + 0.5) as u8;
            if led.is_some() {
                correction.apply([color.r, color.g, color.b].map(dim))
            } else {
                Rgb::BLACK
            }
        }));
    }

    /// Every lit LED in one colour.
    pub fn fill(&self, color: Rgb, correction: &Correction, out: &mut Vec<Rgb>) {
        let color = correction.apply([color.r, color.g, color.b]);
        out.clear();
        out.extend(self.leds.iter().map(|led| if led.is_some() { color } else { Rgb::BLACK }));
    }
}

/// Brightness, colour correction and channel order folded into three lookup tables.
#[derive(Clone)]
pub struct Correction {
    tables: [[u8; 256]; 3],
    order: rgb_core::config::ChannelOrder,
}

impl Correction {
    pub fn new(prefs: &DevicePrefs, brightness: f64) -> Self {
        let level = prefs.brightness * brightness;
        let table = |gain: f64| {
            std::array::from_fn(|i| {
                let v = (i as f64 / 255.0).powf(prefs.gamma) * gain * level;
                (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            })
        };
        Correction { tables: prefs.gain.map(table), order: prefs.order }
    }

    pub fn apply(&self, rgb: [u8; 3]) -> Rgb {
        let corrected = std::array::from_fn(|i| self.tables[i][usize::from(rgb[i])]);
        self.order.arrange(corrected).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgb_core::config::{ChannelOrder, ZonePrefs};

    fn rainbow() -> Sampler {
        let source = include_str!("../../../assets/effects/rainbow.rexf");
        Sampler::new(&rexf::Document::from_json(source).unwrap(), &rexf::Values::new()).unwrap()
    }

    #[test]
    fn correction_is_identity_by_default_and_ordered() {
        let plain = Correction::new(&DevicePrefs::default(), 1.0);
        assert_eq!(plain.apply([1, 128, 255]), Rgb::new(1, 128, 255));
        let prefs = DevicePrefs {
            brightness: 0.5,
            gain: [1.0, 0.5, 0.0],
            order: ChannelOrder::Grb,
            ..Default::default()
        };
        assert_eq!(Correction::new(&prefs, 1.0).apply([255, 255, 255]), Rgb::new(64, 128, 0));
        assert_eq!(Correction::new(&prefs, 0.0).apply([255, 255, 255]), Rgb::BLACK);
    }

    #[test]
    fn zones_can_be_off_reversed_and_resized() {
        let mut header = Zone::strip("h", "Header", 4, 0.5);
        header.resizable_to = Some(10);
        let zones = [Zone::strip("a", "A", 3, 0.0), header];
        let mut prefs = DevicePrefs::default();
        let mut forward = Vec::new();
        let correction = Correction::new(&prefs, 1.0);
        Layout::new(&zones, &prefs).render(&rainbow(), &correction, &mut forward);
        assert_eq!(forward.len(), 7);

        prefs.zones.insert("a".into(), ZonePrefs { reversed: true, ..Default::default() });
        prefs
            .zones
            .insert("h".into(), ZonePrefs { enabled: false, leds: Some(99), ..Default::default() });
        let mut changed = Vec::new();
        Layout::new(&zones, &prefs).render(&rainbow(), &correction, &mut changed);
        assert_eq!(changed.len(), 13, "clamped to the header's limit");
        assert_eq!(Layout::new(&zones, &prefs).zones(), [3, 10]);
        assert_eq!([changed[2], changed[1], changed[0]], forward[..3]);
        assert!(changed[3..].iter().all(|c| *c == Rgb::BLACK));
    }
}
