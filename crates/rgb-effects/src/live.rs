//! Effects that follow sound, temperature or power: the `CONJURE_live` extension.
//!
//! It names parameters of the effect that are not set by a person but by a reading. See
//! `spec/rexf/extensions/CONJURE_live.md`.

use rexf::{Document, ParameterKind, Value, Values};
use rgb_core::{Live, Sense};

pub const EXTENSION: &str = "CONJURE_live";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    Level,
    Bass,
    Middle,
    Treble,
    Pitch,
    Flow,
    GpuTemperature,
    CpuPower,
}

/// One parameter and the reading that moves it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Binding {
    pub parameter: String,
    input: Input,
    /// Readings that give the parameter's lowest and highest value.
    from: f64,
    to: f64,
    min: f64,
    max: f64,
}

/// Whether a reading sets this parameter, so there is nothing to choose.
pub fn is_live(document: &Document, parameter: &str) -> bool {
    declared(document).any(|(id, _)| id == parameter)
}

/// What the effect follows.
pub fn senses(document: &Document) -> Vec<Sense> {
    let mut all: Vec<Sense> = Vec::new();
    for binding in bindings(document, &Values::new()) {
        let sense = binding.input.sense();
        if !all.contains(&sense) {
            all.push(sense);
        }
    }
    all
}

fn declared(document: &Document) -> impl Iterator<Item = (&String, Input)> {
    let extension = document.extensions.get(EXTENSION).and_then(|e| e.get("parameters"));
    let entries = extension.and_then(|p| p.as_object()).into_iter().flatten();
    entries.filter_map(|(id, e)| Some((id, Input::named(e.get("input")?.as_str()?)?)))
}

/// Anything that cannot be used is left out; the parameter then keeps its default.
pub(crate) fn bindings(document: &Document, values: &Values) -> Vec<Binding> {
    let number = |id: &str| {
        let parameter = document.parameters.iter().find(|p| p.id == id)?;
        let ParameterKind::Number { min, max, default, .. } = &parameter.kind else { return None };
        let chosen = match values.get(id) {
            Some(Value::Number(n)) if n.is_finite() => n.clamp(*min, *max),
            _ => *default,
        };
        Some((*min, *max, chosen))
    };
    let bound = |parameter: &str, end: &str, default: f64| {
        let entry = &document.extensions[EXTENSION]["parameters"][parameter][end];
        let chosen = entry["param"].as_str().and_then(number).map(|n| n.2);
        entry.as_f64().or(chosen).unwrap_or(default)
    };
    declared(document)
        .filter_map(|(id, input)| {
            let (min, max, _) = number(id)?;
            let (from, to) = input.range();
            let (from, to) = (bound(id, "from", from), bound(id, "to", to));
            Some(Binding { parameter: id.clone(), input, from, to, min, max })
        })
        .collect()
}

impl Input {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "sound.level" => Input::Level,
            "sound.bass" => Input::Bass,
            "sound.middle" => Input::Middle,
            "sound.treble" => Input::Treble,
            "sound.pitch" => Input::Pitch,
            "sound.flow" => Input::Flow,
            "gpu.temperature" => Input::GpuTemperature,
            "cpu.power" => Input::CpuPower,
            _ => return None,
        })
    }

    fn sense(self) -> Sense {
        match self {
            Input::GpuTemperature => Sense::GpuTemperature,
            Input::CpuPower => Sense::CpuPower,
            _ => Sense::Sound,
        }
    }

    fn range(self) -> (f64, f64) {
        match self {
            Input::GpuTemperature => (40.0, 80.0),
            Input::CpuPower => (40.0, 160.0),
            _ => (0.0, 1.0),
        }
    }

    fn read(self, live: &Live) -> Option<f64> {
        Some(f64::from(match self {
            Input::Level => live.level,
            Input::Bass => live.bass,
            Input::Middle => live.middle,
            Input::Treble => live.treble,
            Input::Pitch => live.pitch,
            Input::Flow => live.flow,
            Input::GpuTemperature => live.gpu_temperature?,
            Input::CpuPower => live.cpu_power?,
        }))
    }
}

impl Binding {
    /// The parameter's value for a reading, or `None` while there is none.
    pub fn value(&self, live: &Live) -> Option<f64> {
        let reading = self.input.read(live)?;
        let share = if self.to > self.from {
            (reading - self.from) / (self.to - self.from)
        } else {
            f64::from(u8::from(reading >= self.from))
        };
        Some(self.at(share))
    }

    /// The value a share of the way from the lowest to the highest, in steps too small to see.
    pub fn at(&self, share: f64) -> f64 {
        const STEPS: f64 = 1024.0;
        let share = (share.clamp(0.0, 1.0) * STEPS).round() / STEPS;
        self.min + (self.max - self.min) * share
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Player;

    fn effect(name: &str) -> Document {
        let (library, _) = crate::Library::load(std::path::Path::new("does-not-exist"));
        library.find(name).unwrap().document.clone()
    }

    fn seen(player: &mut Player, live: &Live, x: f64) -> u32 {
        player.set_live(Some(live));
        player.set_time(0.0);
        player.sampler().rgb8(x, 0.5).map(u32::from).iter().sum()
    }

    #[test]
    fn music_pulses_and_measures() {
        let document = effect("Music");
        assert_eq!(senses(&document), [Sense::Sound]);
        let quiet = Live::default();
        let loud = Live { level: 1.0, ..Default::default() };
        let half = Live { level: 0.5, ..Default::default() };
        let mut pulse = Player::new(&document, &Values::new(), false).unwrap();
        for x in [0.0, 0.5, 1.0] {
            let (q, h, l) = (
                seen(&mut pulse, &quiet, x),
                seen(&mut pulse, &half, x),
                seen(&mut pulse, &loud, x),
            );
            assert!(q > 0 && q < h / 2 && h < l, "{q} {h} {l}");
        }
        let style = Values::from([("style".to_string(), Value::Text("meter".into()))]);
        let mut meter = Player::new(&document, &style, false).unwrap();
        assert_eq!([0.0, 0.5, 1.0].map(|x| seen(&mut meter, &quiet, x)), [0; 3]);
        assert!(seen(&mut meter, &half, 0.5) > 200);
        assert_eq!(seen(&mut meter, &half, 0.0), 0, "it grows from the middle");
        assert!(seen(&mut meter, &loud, 0.0) > 200);
        assert!(meter.moves_after(1e9));
    }

    #[test]
    fn music_changes_color_with_the_sound() {
        let document = effect("Music");
        let mut player = Player::new(&document, &Values::new(), false).unwrap();
        let mut color = |live: Live| {
            player.set_live(Some(&live));
            player.set_time(0.0);
            let [r, g, b] = player.sampler().rgb8(0.5, 0.5).map(f64::from);
            // Without its brightness.
            let most = r.max(g).max(b);
            [r / most, g / most, b / most]
        };
        let base = Live { level: 0.8, middle: 0.8, bass: 0.1, pitch: 0.2, ..Default::default() };
        let start = color(base.clone());
        for (what, live) in [
            ("a higher note", Live { pitch: 0.8, ..base.clone() }),
            ("a bass hit", Live { bass: 1.0, ..base.clone() }),
            ("the next beat", Live { flow: 0.21, bass: 1.0, ..base.clone() }),
        ] {
            let now = color(live);
            let change: f64 = start.iter().zip(now).map(|(a, b)| (a - b).abs()).sum();
            assert!(change > 0.4, "{what}: {start:.2?} to {now:.2?}");
        }
    }

    #[test]
    fn power_runs_between_the_chosen_limits() {
        let document = effect("CPU Power");
        assert_eq!(senses(&document), [Sense::CpuPower]);
        let mut player = Player::new(&document, &Values::new(), false).unwrap();
        let mut color = |watts| {
            player.set_live(Some(&Live { cpu_power: Some(watts), ..Default::default() }));
            player.set_time(0.0);
            player.sampler().rgb8(0.5, 0.5)
        };
        assert_eq!(color(5.0), color(40.0));
        assert_eq!(color(160.0), color(400.0));
        assert!(color(40.0) != color(100.0) && color(100.0) != color(160.0));
    }

    #[test]
    fn temperature_runs_between_the_chosen_limits() {
        let document = effect("GPU Temperature");
        assert_eq!(senses(&document), [Sense::GpuTemperature]);
        assert!(is_live(&document, "heat") && !is_live(&document, "hot"));
        let color = |values: &Values, celsius| {
            let mut player = Player::new(&document, values, false).unwrap();
            player.set_live(Some(&Live { gpu_temperature: celsius, ..Default::default() }));
            player.set_time(0.0);
            player.sampler().rgb8(0.5, 0.5)
        };
        let normal = Values::new();
        let (cool, hot) = ([0x00, 0x50, 0xff], [0xff, 0x14, 0x00]);
        for (celsius, expected) in [(-300.0, cool), (40.0, cool), (80.0, hot), (1e9, hot)] {
            assert_eq!(color(&normal, Some(celsius)), expected, "{celsius}");
        }
        assert_ne!(color(&normal, None), color(&normal, Some(20.0)), "unknown is not cool");
        let limits = |cool, hot| {
            let set = |id: &str, v| (id.to_string(), Value::Number(v));
            Values::from([set("cool", cool), set("hot", hot), set("heat", 1.0)])
        };
        assert_eq!(color(&limits(50.0, 60.0), Some(60.0)), hot);
        assert_eq!(color(&limits(70.0, 50.0), Some(69.0)), cool, "limits the wrong way round");
        assert_eq!(color(&limits(70.0, 50.0), Some(70.0)), hot);
    }

    #[test]
    fn foreign_or_broken_data_is_ignored() {
        let mut document = effect("Music");
        for data in [
            r#"{"parameters":{"level":{"input":"brain.waves"},"nobody":{"input":"sound.bass"},"colors":{"input":"sound.bass"},"bass":7}}"#,
            r#"{"parameters":[1]}"#,
            "3",
        ] {
            document.extensions.insert(EXTENSION.into(), serde_json::from_str(data).unwrap());
            assert_eq!(bindings(&document, &Values::new()), []);
            assert!(Player::new(&document, &Values::new(), false).unwrap().senses().is_empty());
        }
    }
}
