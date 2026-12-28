//! Effects that follow sound, the screen, temperature or power: the `CONJURE_live` extension.
//!
//! It names parameters of the effect that are not set by a person but by a reading. See
//! `spec/rexf/extensions/CONJURE_live.md`.

use rexf::{Document, ParameterKind, Value, Values};
use rgb_core::{Live, Rgb, Sense};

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
    ScreenAcross,
    ScreenAverage,
    Cover,
}

/// One parameter and the reading that sets it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Binding {
    pub parameter: String,
    input: Input,
    result: Kind,
    /// What a person chose, for when there is no reading. Only a parameter that is not always
    /// followed is theirs to choose.
    pub chosen: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// The readings that give the parameter's lowest and highest value, and those. `gain` makes it
    /// get there sooner or later.
    Number { from: f64, to: f64, gain: f64, min: f64, max: f64 },
    /// As many colors as the parameter takes.
    Colors { least: usize, most: usize },
}

/// Whether a reading always sets this parameter, so there is nothing to choose.
pub fn is_live(document: &Document, parameter: &str) -> bool {
    declared(document).any(|(id, _)| {
        id == parameter && document.extensions[EXTENSION]["parameters"][id]["when"].is_null()
    })
}

/// What the effect follows with these values.
pub fn senses(document: &Document, values: &Values) -> Vec<Sense> {
    senses_of(&bindings(document, values))
}

pub(crate) fn senses_of(bindings: &[Binding]) -> Vec<Sense> {
    let mut all: Vec<Sense> = Vec::new();
    for binding in bindings {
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
    let parameter = |id: &str| document.parameters.iter().find(|p| p.id == id);
    let value = |id: &str| {
        let parameter = parameter(id)?;
        let chosen = values.get(id).filter(|v| parameter.accepts(v)).cloned();
        Some(chosen.unwrap_or_else(|| parameter.default_value()))
    };
    let number = |id: &str| match value(id)? {
        Value::Number(n) => Some(n),
        _ => None,
    };
    let entry = |id: &str| &document.extensions[EXTENSION]["parameters"][id];
    let bound = |id: &str, end: &str, default: f64| {
        let end = &entry(id)[end];
        let chosen = end["param"].as_str().and_then(number);
        end.as_f64().or(chosen).unwrap_or(default)
    };
    let gain = |id: &str| {
        let gain = &entry(id)["gain"];
        let chosen = gain["param"].as_str().and_then(number);
        let scaled = chosen.map(|v| v * gain["scale"].as_f64().unwrap_or(1.0));
        gain.as_f64().or(scaled).unwrap_or(1.0).max(0.0)
    };
    let wanted = |id: &str| {
        let when = &entry(id)["when"];
        when.is_null()
            || match when["param"].as_str().and_then(value) {
                Some(Value::Text(t)) => when["is"].as_str() == Some(&t),
                Some(Value::Boolean(b)) => when["is"].as_bool() == Some(b),
                Some(Value::Number(n)) => when["is"].as_f64() == Some(n),
                _ => false,
            }
    };
    declared(document)
        .filter(|(id, _)| wanted(id))
        .filter_map(|(id, input)| {
            let result = match (&parameter(id)?.kind, input.range()) {
                (ParameterKind::Number { min, max, .. }, Some((from, to))) => {
                    let (from, to) = (bound(id, "from", from), bound(id, "to", to));
                    Kind::Number { from, to, gain: gain(id), min: *min, max: *max }
                }
                (ParameterKind::Palette { min_stops, max_stops, .. }, None) => Kind::Colors {
                    least: min_stops.unwrap_or(1),
                    most: max_stops.unwrap_or(rexf::MAX_STOPS),
                },
                _ => return None,
            };
            let chosen = values.get(id).filter(|_| !entry(id)["when"].is_null()).cloned();
            Some(Binding { parameter: id.clone(), input, result, chosen })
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
            "sound.cover" => Input::Cover,
            "gpu.temperature" => Input::GpuTemperature,
            "cpu.power" => Input::CpuPower,
            "screen.across" => Input::ScreenAcross,
            "screen.average" => Input::ScreenAverage,
            _ => return None,
        })
    }

    fn sense(self) -> Sense {
        match self {
            Input::GpuTemperature => Sense::GpuTemperature,
            Input::CpuPower => Sense::CpuPower,
            Input::ScreenAcross | Input::ScreenAverage => Sense::Screen,
            Input::Cover => Sense::Cover,
            _ => Sense::Sound,
        }
    }

    /// The usual ends of a number, or `None` for colors.
    fn range(self) -> Option<(f64, f64)> {
        match self {
            Input::GpuTemperature => Some((40.0, 80.0)),
            Input::CpuPower => Some((40.0, 160.0)),
            Input::ScreenAcross | Input::ScreenAverage | Input::Cover => None,
            _ => Some((0.0, 1.0)),
        }
    }

    fn number(self, live: &Live) -> Option<f64> {
        Some(f64::from(match self {
            Input::Level => live.level,
            Input::Bass => live.bass,
            Input::Middle => live.middle,
            Input::Treble => live.treble,
            Input::Pitch => live.pitch,
            Input::Flow => live.flow,
            Input::GpuTemperature => live.gpu_temperature?,
            Input::CpuPower => live.cpu_power?,
            Input::ScreenAcross | Input::ScreenAverage | Input::Cover => return None,
        }))
    }

    fn colors(self, live: &Live) -> Vec<Rgb> {
        match self {
            Input::ScreenAcross => live.screen.clone(),
            Input::ScreenAverage => average(&live.screen).into_iter().collect(),
            Input::Cover => live.cover.clone(),
            _ => Vec::new(),
        }
    }
}

fn average(colors: &[Rgb]) -> Option<Rgb> {
    let n = colors.len() as f64;
    let mean = |part: fn(&Rgb) -> u8| {
        // Of the light, not of the numbers for it.
        let light = colors.iter().map(|c| (f64::from(part(c)) / 255.0).powf(2.2)).sum::<f64>() / n;
        (light.powf(1.0 / 2.2) * 255.0).round() as u8
    };
    (!colors.is_empty()).then(|| [mean(|c| c.r), mean(|c| c.g), mean(|c| c.b)].into())
}

impl Binding {
    /// The parameter's value for a reading, or `None` while there is none.
    pub fn value(&self, live: &Live) -> Option<Value> {
        match self.result {
            Kind::Number { from, to, gain, .. } => {
                let reading = self.input.number(live)?;
                self.at(if to > from {
                    (reading - from) / (to - from) * gain
                } else {
                    f64::from(u8::from(reading >= from))
                })
            }
            Kind::Colors { least, most } => {
                let all = self.input.colors(live);
                let count = all.len().min(most);
                // If they are too many, the ones left out are spread evenly.
                let pick = |i: usize| all[(2 * i + 1) * all.len() / (2 * count)];
                (count >= least.max(1)).then(|| {
                    let stop = |c: Rgb| rexf::Color::from_rgb8([c.r, c.g, c.b]).into();
                    Value::Stops((0..count).map(|i| stop(pick(i))).collect())
                })
            }
        }
    }

    /// For a number, the value a share of the way from the lowest to the highest, in steps too
    /// small to see.
    pub fn at(&self, share: f64) -> Option<Value> {
        const STEPS: f64 = 1024.0;
        let Kind::Number { min, max, .. } = self.result else { return None };
        let share = (share.clamp(0.0, 1.0) * STEPS).round() / STEPS;
        Some(Value::Number(min + (max - min) * share))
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
        assert_eq!(senses(&document, &Values::new()), [Sense::Sound]);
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
    fn music_reacts_as_strongly_as_chosen() {
        let document = effect("Music");
        let some = Live { level: 0.3, bass: 0.2, pitch: 0.5, ..Default::default() };
        let show = |percent: f64, live: &Live| {
            let values = Values::from([("sensitivity".to_string(), Value::Number(percent))]);
            seen(&mut Player::new(&document, &values, false).unwrap(), live, 0.5)
        };
        let (weak, normal, strong) = (show(20.0, &some), show(100.0, &some), show(300.0, &some));
        assert!(weak < normal && normal < strong, "{weak} {normal} {strong}");
        assert_eq!(
            normal,
            seen(&mut Player::new(&document, &Values::new(), false).unwrap(), &some, 0.5)
        );
        let silence = Live::default();
        assert_eq!(show(20.0, &silence), show(300.0, &silence), "silence stays silence");
        // Only how loud it is, not how high.
        let bindings =
            bindings(&document, &Values::from([("sensitivity".into(), Value::Number(300.0))]));
        let value = |id: &str| bindings.iter().find(|b| b.parameter == id).unwrap().value(&some);
        assert_eq!(value("pitch"), Some(Value::Number(0.5)));
        assert_eq!(value("level"), Some(Value::Number(922.0 / 1024.0)));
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
        assert_eq!(senses(&document, &Values::new()), [Sense::CpuPower]);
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
        assert_eq!(senses(&document, &Values::new()), [Sense::GpuTemperature]);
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
    fn music_can_take_its_colors_from_the_cover() {
        let document = effect("Music");
        let text = |id: &str, v: &str| (id.to_string(), Value::Text(v.into()));
        let green: rexf::Color = "#00ff00".parse().unwrap();
        let mine = ("colors".to_string(), Value::Stops(vec![green.into()]));
        let own = Values::from([mine.clone()]);
        let cover = Values::from([mine, text("source", "cover")]);
        assert_eq!(senses(&document, &own), [Sense::Sound]);
        let both = senses(&document, &cover);
        assert!(both.contains(&Sense::Sound) && both.contains(&Sense::Cover), "{both:?}");
        assert!(!is_live(&document, "colors"), "they are still for people to choose");

        let red = vec![Rgb::new(255, 0, 0); 3];
        let playing = Live { level: 1.0, cover: red, ..Default::default() };
        let silent = Live { cover: Vec::new(), ..playing.clone() };
        let show = |values: &Values, live: &[&Live]| {
            let mut player = Player::new(&document, values, false).unwrap();
            live.iter().for_each(|l| player.set_live(Some(l)));
            player.set_time(0.0);
            player.sampler().rgb8(0.5, 0.5)
        };
        let (red, green) = (show(&cover, &[&playing]), show(&own, &[&playing]));
        assert!(
            red[0] > 200 && red[1] < 40 && green[1] > 200 && green[0] < 40,
            "{red:?} {green:?}"
        );
        assert_eq!(show(&cover, &[&playing, &silent]), green, "without a cover, the chosen ones");
    }

    #[test]
    fn the_screen_is_laid_out_from_left_to_right() {
        let document = effect("Screen");
        assert_eq!(senses(&document, &Values::new()), [Sense::Screen]);
        let mut screen = vec![Rgb::new(0, 0, 255); 8];
        screen.extend([Rgb::new(255, 0, 0); 8]);
        let live = Live { screen, ..Default::default() };
        let seen = |layout: &str, x: f64| {
            let values = Values::from([("layout".to_string(), Value::Text(layout.into()))]);
            let mut player = Player::new(&document, &values, false).unwrap();
            player.set_live(Some(&live));
            player.set_time(0.0);
            player.sampler().rgb8(x, 0.5)
        };
        assert_eq!((seen("across", 0.1), seen("across", 0.9)), ([0, 0, 255], [255, 0, 0]));
        let [r, g, b] = seen("same", 0.1);
        assert!(r == b && r > 160 && g == 0, "half of each: {r} {g} {b}");
        assert_eq!(seen("same", 0.1), seen("same", 0.9));
    }

    #[test]
    fn colors_are_as_many_as_the_effect_takes() {
        let colors = |least, most, n: u8| {
            let result = Kind::Colors { least, most };
            let parameter = "colors".into();
            let binding = Binding { parameter, input: Input::Cover, result, chosen: None };
            let cover = (0..n).map(|i| Rgb::new(i, 0, 0)).collect();
            match binding.value(&Live { cover, ..Default::default() }) {
                Some(Value::Stops(s)) => s.iter().map(|s| s.color.to_rgb8()[0]).collect(),
                _ => Vec::new(),
            }
        };
        assert_eq!(colors(1, 8, 3), [0, 1, 2]);
        assert_eq!(colors(1, 3, 9), [1, 4, 7]);
        assert!(colors(2, 8, 1).is_empty());
        assert!(colors(0, 8, 0).is_empty());
    }

    #[test]
    fn foreign_or_broken_data_is_ignored() {
        let mut document = effect("Music");
        for data in [
            r#"{"parameters":{"level":{"input":"brain.waves"},"nobody":{"input":"sound.bass"},"colors":{"input":"sound.bass"},"bass":7}}"#,
            r#"{"parameters":{"level":{"input":"sound.cover"},"bass":{"input":"sound.bass","when":{"param":"nobody","is":1}}}}"#,
            r#"{"parameters":[1]}"#,
            "3",
        ] {
            document.extensions.insert(EXTENSION.into(), serde_json::from_str(data).unwrap());
            assert_eq!(bindings(&document, &Values::new()), []);
            assert!(Player::new(&document, &Values::new(), false).unwrap().senses().is_empty());
        }
    }
}
