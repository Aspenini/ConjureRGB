//! Built-in and imported effects. All of them are REXF files; there is no other format.

use rexf::Document;
use std::path::{Path, PathBuf};

const BUILT_IN: &[&str] = &[
    include_str!("../../../assets/effects/neon-shift.rexf"),
    include_str!("../../../assets/effects/static.rexf"),
    include_str!("../../../assets/effects/breathing.rexf"),
    include_str!("../../../assets/effects/color-cycle.rexf"),
    include_str!("../../../assets/effects/rainbow.rexf"),
    include_str!("../../../assets/effects/gradient.rexf"),
    include_str!("../../../assets/effects/wave.rexf"),
    include_str!("../../../assets/effects/sequence.rexf"),
    include_str!("../../../assets/effects/image.rexf"),
    include_str!("../../../assets/effects/ember.rexf"),
    include_str!("../../../assets/effects/aurora.rexf"),
    include_str!("../../../assets/effects/ocean.rexf"),
    include_str!("../../../assets/effects/sunset.rexf"),
    include_str!("../../../assets/effects/starlight.rexf"),
    include_str!("../../../assets/effects/starry-night.rexf"),
    include_str!("../../../assets/effects/fire.rexf"),
    include_str!("../../../assets/effects/rain.rexf"),
    include_str!("../../../assets/effects/storm.rexf"),
    include_str!("../../../assets/effects/comet.rexf"),
    include_str!("../../../assets/effects/scanner.rexf"),
    include_str!("../../../assets/effects/ripple.rexf"),
    include_str!("../../../assets/effects/plasma.rexf"),
    include_str!("../../../assets/effects/heartbeat.rexf"),
    include_str!("../../../assets/effects/music.rexf"),
    include_str!("../../../assets/effects/screen.rexf"),
    include_str!("../../../assets/effects/gpu-temperature.rexf"),
    include_str!("../../../assets/effects/cpu-power.rexf"),
];

#[derive(Debug, Clone)]
pub struct Effect {
    pub id: String,
    pub document: Document,
    /// Where an imported effect is stored; built-in ones have no file.
    pub file: Option<PathBuf>,
    /// Whether it is newer than its file.
    unsaved: bool,
}

pub struct Library {
    dir: PathBuf,
    effects: Vec<Effect>,
}

impl Library {
    /// Loads the built-in effects and every readable file in `dir`. Files that cannot be used are
    /// reported and left where they are.
    pub fn load(dir: &Path) -> (Self, Vec<String>) {
        let mut effects: Vec<Effect> = BUILT_IN
            .iter()
            .map(|source| {
                let document = Document::from_json(source).expect("built-in effects are valid");
                let id = document.metadata.id.clone().expect("built-in effects have ids");
                Effect { id, document, file: None, unsaved: false }
            })
            .collect();
        let mut problems = Vec::new();
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(rexf::EXTENSION)));
        files.sort();
        for file in files {
            let loaded = std::fs::read_to_string(&file)
                .map_err(|e| e.to_string())
                .and_then(|s| Document::from_json(&s).map_err(|e| e.to_string()));
            match loaded {
                Ok(document) => {
                    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
                    let id = format!("user.{stem}");
                    effects.push(Effect { id, document, file: Some(file), unsaved: false });
                }
                Err(e) => problems.push(format!("{}: {e}", file.display())),
            }
        }
        (Library { dir: dir.into(), effects }, problems)
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }

    pub fn get(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|e| e.id == id)
    }

    /// Finds an effect by id or, for people typing, by name in any case.
    pub fn find(&self, name: &str) -> Option<&Effect> {
        // "neon-shift" and "Neon Shift" are the same name.
        let plain = |s: &str| s.to_lowercase().replace(['-', '_'], " ");
        let wanted = plain(name);
        self.get(name)
            .or_else(|| self.effects.iter().find(|e| plain(&e.document.metadata.name) == wanted))
    }

    /// Validates and stores an effect. Importing the same effect again replaces it; a different
    /// one with the same name gets a name of its own.
    pub fn import(&mut self, source: &str) -> Result<(String, Vec<String>), String> {
        let (document, warnings) = read(source)?;
        let slug = slug(&document.metadata.name);
        let same = |e: &Effect| {
            e.document == document
                || (document.metadata.id.is_some()
                    && e.document.metadata.id == document.metadata.id)
        };
        let existing = self.effects.iter().find(|e| e.file.is_some() && same(e));
        let id = existing.map(|e| e.id.clone()).unwrap_or_else(|| {
            let mut n = 1;
            loop {
                let id = if n == 1 { format!("user.{slug}") } else { format!("user.{slug}-{n}") };
                if self.get(&id).is_none() {
                    return id;
                }
                n += 1;
            }
        });
        let stem = id.strip_prefix("user.").unwrap_or(&id);
        let file = self.dir.join(format!("{stem}.{}", rexf::EXTENSION));
        rgb_core::config::write_atomic(&file, document.to_json().as_bytes())
            .map_err(|e| format!("cannot store the effect: {e}"))?;
        self.effects.retain(|e| e.id != id);
        self.effects.push(Effect { id: id.clone(), document, file: Some(file), unsaved: false });
        Ok((id, warnings))
    }

    /// Replaces an imported effect, which keeps its id and place. [`Library::save`] stores it.
    pub fn replace(&mut self, id: &str, source: &str) -> Result<(), String> {
        let effect =
            self.effects.iter_mut().find(|e| e.id == id).ok_or("there is no such effect")?;
        if effect.file.is_none() {
            return Err("built-in effects cannot be changed".into());
        }
        let (document, _) = read(source)?;
        if effect.document != document {
            (effect.document, effect.unsaved) = (document, true);
        }
        Ok(())
    }

    /// Stores what was replaced. What cannot be stored is tried again the next time.
    pub fn save(&mut self) -> Result<(), String> {
        let mut result = Ok(());
        for effect in self.effects.iter_mut().filter(|e| e.unsaved) {
            let Some(file) = &effect.file else { continue };
            match rgb_core::config::write_atomic(file, effect.document.to_json().as_bytes()) {
                Ok(()) => effect.unsaved = false,
                Err(e) => result = Err(format!("cannot store the effect: {e}")),
            }
        }
        result
    }

    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        let effect = self.get(id).ok_or("there is no such effect")?;
        let file = effect.file.as_ref().ok_or("built-in effects cannot be deleted")?;
        std::fs::remove_file(file).map_err(|e| format!("cannot delete the effect: {e}"))?;
        self.effects.retain(|e| e.id != id);
        Ok(())
    }
}

/// Reads an effect that is to be stored, and what may surprise about it.
fn read(source: &str) -> Result<(Document, Vec<String>), String> {
    let (document, issues) = Document::check(source).map_err(|e| e.to_string())?;
    let (errors, warnings): (Vec<_>, Vec<_>) =
        issues.into_iter().partition(|i| i.severity == rexf::Severity::Error);
    if !errors.is_empty() {
        return Err(rexf::Error::Invalid(errors).to_string());
    }
    Ok((document, warnings.iter().map(ToString::to_string).collect()))
}

/// A safe file name: imported names are untrusted, so only plain ASCII survives.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    // The prefix also keeps clear of names Windows reserves, such as CON.
    if out.is_empty() { "effect".into() } else { format!("fx-{out}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_however_they_are_written() {
        let (library, _) = Library::load(Path::new("does-not-exist"));
        for name in ["Neon Shift", "neon-shift", "org.conjurergb.neon-shift"] {
            assert_eq!(library.find(name).unwrap().id, "org.conjurergb.neon-shift");
        }
        assert!(library.find("neon").is_none());
    }

    #[test]
    fn built_in_effects_load_cleanly() {
        for source in BUILT_IN {
            let (document, issues) = Document::check(source).unwrap();
            assert!(issues.is_empty(), "{}: {issues:?}", document.metadata.name);
        }
    }

    #[test]
    fn built_in_effects_repeat_without_a_jump() {
        for source in BUILT_IN {
            let document = Document::from_json(source).unwrap();
            let mut sampler = rexf::Sampler::new(&document, &rexf::Values::default()).unwrap();
            for i in 0..=40 {
                let (x, y) = (f64::from(i) / 40.0, f64::from(i * 7 % 41) / 40.0);
                sampler.set_time(0.0);
                let first = sampler.rgb8(x, y);
                sampler.set_time(document.duration * (1.0 - 1e-6));
                let last = sampler.rgb8(x, y);
                let jump = (0..3).map(|c| first[c].abs_diff(last[c])).max().unwrap();
                assert!(jump <= 2, "{}: {first:?} after {last:?}", document.metadata.name);
            }
        }
    }

    /// The numbers are from a recording of ASUS's effect, see `docs/references/starry-night.md`.
    #[test]
    fn starry_night_twinkles_as_recorded() {
        const LEDS: usize = 120;
        const FRAMES: usize = 739;
        let source = include_str!("../../../assets/effects/starry-night.rexf");
        let document = Document::from_json(source).unwrap();
        let mut sampler = rexf::Sampler::new(&document, &rexf::Values::default()).unwrap();
        let frames: Vec<Vec<u8>> = (0..FRAMES)
            .map(|frame| {
                sampler.set_time(frame as f64 * 0.0781);
                (0..LEDS).map(|i| sampler.rgb8(i as f64 / (LEDS - 1) as f64, 0.5)[0]).collect()
            })
            .collect();
        let share = |f: &dyn Fn(u8) -> f64| {
            frames.iter().flatten().map(|v| f(*v)).sum::<f64>() / (LEDS * FRAMES) as f64
        };
        let dark = share(&|v| f64::from(u8::from(v == 0)));
        assert!((dark - 0.33).abs() < 0.04, "{dark} of the time dark");
        let level = share(&|v| f64::from(v) / 255.0);
        assert!((level - 0.30).abs() < 0.03, "{level} on average");
        // No light follows another one nearby, which would look like movement.
        for lag in 1..=30 {
            let near = (0..LEDS - lag)
                .flat_map(|i| frames.iter().map(move |f| f[i].abs_diff(f[i + lag])))
                .map(f64::from)
                .sum::<f64>()
                / ((LEDS - lag) * FRAMES) as f64;
            assert!(near > 75.0, "lights {lag} apart differ by only {near}");
        }
        // The strip as a whole neither flashes nor goes out.
        for frame in &frames {
            let level = frame.iter().map(|v| f64::from(*v)).sum::<f64>() / LEDS as f64;
            assert!((35.0..=125.0).contains(&level), "{level}");
        }
    }

    #[test]
    fn import_replace_and_delete() {
        let dir = std::env::temp_dir().join(format!("conjure-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (mut library, _) = Library::load(&dir);
        let built_in = library.effects().len();
        let effect = |name: &str, color: &str| {
            format!(
                r#"{{"rexf":"1.0","metadata":{{"name":"{name}"}},"duration":1,
                "layers":[{{"type":"solid","color":"{color}"}}]}}"#
            )
        };
        let (a, warnings) = library.import(&effect("../..\\\\CON", "#ff0000")).unwrap();
        assert_eq!(a, "user.fx-con");
        assert_eq!(warnings.len(), 1, "no licence");
        let (b, _) = library.import(&effect("con", "#00ff00")).unwrap();
        assert_eq!(b, "user.fx-con-2");
        assert_eq!(library.import(&effect("con", "#00ff00")).unwrap().0, b, "imported twice");
        assert!(library.import("{}").is_err());

        // An edit is stored when asked for, and does not move the effect.
        library.replace(&a, &effect("Red", "#ee0000")).unwrap();
        assert!(library.replace(&a, "{}").is_err());
        assert!(library.replace("org.conjurergb.static", &effect("Red", "#ee0000")).is_err());
        let name = |library: &Library| library.get(&a).unwrap().document.metadata.name.clone();
        assert_eq!(name(&library), "Red");
        assert_ne!(name(&Library::load(&dir).0), "Red");
        library.save().unwrap();
        assert_eq!(library.effects()[built_in].id, a);

        let (mut again, problems) = Library::load(&dir);
        assert_eq!(name(&again), "Red");
        assert_eq!((again.effects().len(), problems.len()), (built_in + 2, 0));
        again.delete(&a).unwrap();
        assert!(again.get(&a).is_none());
        assert!(again.delete("org.conjurergb.static").is_err());
        std::fs::write(dir.join("broken.rexf"), "nope").unwrap();
        let (last, problems) = Library::load(&dir);
        assert_eq!((last.effects().len(), problems.len()), (built_in + 1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
