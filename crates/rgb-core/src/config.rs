//! The application's own settings. Portable effects are REXF files and are never stored here;
//! only which one is selected and the values picked for its parameters.

use crate::{DeviceInfo, ExitAction, LogLevel, Zone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

/// Format of the file this build writes.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub lighting: Lighting,
    pub settings: Settings,
    pub devices: BTreeMap<String, DevicePrefs>,
    /// Name of the profile in use. What it holds is the rest of this file, so every change goes
    /// into it and switching loses nothing.
    pub profile: String,
    /// The profiles that are not in use, by name.
    pub other_profiles: BTreeMap<String, Profile>,
}

/// Lighting, and what each device does with it. How a device's colors are corrected and how many
/// LEDs it has are about the hardware, so they are the same in every profile.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub lighting: Lighting,
    pub devices: BTreeMap<String, ProfileDevice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProfileDevice {
    pub enabled: bool,
    pub brightness: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lighting {
    /// Id of the selected effect.
    pub effect: String,
    /// Values picked for each effect's parameters, by effect id. Defaults are not stored.
    pub parameters: BTreeMap<String, rexf::Values>,
    /// How effects play that have no entry in `playback`. It is what older versions used for all.
    #[serde(flatten)]
    pub usual: Playback,
    /// How each effect plays, by effect id, once that has been changed.
    pub playback: BTreeMap<String, Playback>,
    pub paused: bool,
    /// For effects that follow sound.
    pub listen: crate::Listen,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub speed: f64,
    pub brightness: f64,
    pub reverse: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Updates per second; each device is also held to its own limit.
    pub fps: u32,
    /// Keep the engine running when the window closes.
    pub background: bool,
    pub start_at_login: bool,
    /// Close ASUS's lighting service whenever it runs. The one exception to leaving other
    /// programs alone, and only at the user's wish.
    pub close_aura: bool,
    /// Look for a newer version when the window opens. The one use of the network.
    pub check_updates: bool,
    pub lifecycle: Lifecycle,
    pub log_level: LogLevel,
    pub appearance: Appearance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// What happens to devices around the edges of the engine's life.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lifecycle {
    pub exit: ExitAction,
    pub shutdown: ExitAction,
    pub sleep: ExitAction,
    pub wake: WakeAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WakeAction {
    #[default]
    Resume,
    /// Leave the device as it woke up until the user turns it on again.
    LeaveAlone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicePrefs {
    /// Last seen name, so a disconnected device can still be listed.
    pub name: String,
    pub enabled: bool,
    /// The user accepted that this device's driver is experimental.
    pub accepted_experimental: bool,
    pub brightness: f64,
    /// Multipliers for red, green and blue, `0..=1`.
    pub gain: [f64; 3],
    pub gamma: f64,
    pub order: ChannelOrder,
    pub zones: BTreeMap<String, ZonePrefs>,
    /// Overrides of the application-wide behaviour.
    pub exit: Option<ExitAction>,
    pub shutdown: Option<ExitAction>,
    pub sleep: Option<ExitAction>,
    pub wake: Option<WakeAction>,
}

impl DevicePrefs {
    /// What a device starts with before anything about it is changed.
    pub fn first(info: &DeviceInfo) -> Self {
        DevicePrefs { gamma: info.gamma, ..Default::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZonePrefs {
    pub enabled: bool,
    pub reversed: bool,
    /// LED count of a resizable zone.
    pub leds: Option<usize>,
}

/// The order in which hardware expects the three channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ChannelOrder {
    #[default]
    Rgb,
    Rbg,
    Grb,
    Gbr,
    Brg,
    Bgr,
}

impl ChannelOrder {
    pub const ALL: [(ChannelOrder, &'static str); 6] = [
        (ChannelOrder::Rgb, "RGB"),
        (ChannelOrder::Rbg, "RBG"),
        (ChannelOrder::Grb, "GRB"),
        (ChannelOrder::Gbr, "GBR"),
        (ChannelOrder::Brg, "BRG"),
        (ChannelOrder::Bgr, "BGR"),
    ];

    pub fn arrange(self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        match self {
            ChannelOrder::Rgb => [r, g, b],
            ChannelOrder::Rbg => [r, b, g],
            ChannelOrder::Grb => [g, r, b],
            ChannelOrder::Gbr => [g, b, r],
            ChannelOrder::Brg => [b, r, g],
            ChannelOrder::Bgr => [b, g, r],
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: VERSION,
            lighting: Lighting::default(),
            settings: Settings::default(),
            devices: BTreeMap::new(),
            profile: FIRST_PROFILE.into(),
            other_profiles: BTreeMap::new(),
        }
    }
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting {
            effect: "org.conjurergb.neon-shift".into(),
            parameters: BTreeMap::new(),
            usual: Playback::default(),
            playback: BTreeMap::new(),
            paused: false,
            listen: Default::default(),
        }
    }
}

impl Default for Playback {
    fn default() -> Self {
        Playback { speed: 1.0, brightness: 1.0, reverse: false }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            fps: 30,
            background: true,
            start_at_login: false,
            close_aura: false,
            check_updates: true,
            lifecycle: Lifecycle::default(),
            log_level: LogLevel::Normal,
            appearance: Appearance::System,
        }
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Lifecycle {
            exit: ExitAction::KeepLast,
            shutdown: ExitAction::TurnOff,
            sleep: ExitAction::TurnOff,
            wake: WakeAction::Resume,
        }
    }
}

impl Default for DevicePrefs {
    fn default() -> Self {
        DevicePrefs {
            name: String::new(),
            enabled: false,
            accepted_experimental: false,
            brightness: 1.0,
            gain: [1.0; 3],
            gamma: 1.0,
            order: ChannelOrder::Rgb,
            zones: BTreeMap::new(),
            exit: None,
            shutdown: None,
            sleep: None,
            wake: None,
        }
    }
}

impl Default for ZonePrefs {
    fn default() -> Self {
        ZonePrefs { enabled: true, reversed: false, leds: None }
    }
}

/// What the profile is called that there is from the start.
pub const FIRST_PROFILE: &str = "Default";
/// Longest name of a profile, in characters.
pub const PROFILE_NAME: usize = 40;

pub const SPEED: std::ops::RangeInclusive<f64> = 0.1..=4.0;
pub const FPS: std::ops::RangeInclusive<u32> = 5..=60;
pub const GAMMA: std::ops::RangeInclusive<f64> = 0.5..=3.0;

fn within(v: f64, range: std::ops::RangeInclusive<f64>, fallback: f64) -> f64 {
    if v.is_finite() { v.clamp(*range.start(), *range.end()) } else { fallback }
}

impl Playback {
    fn sanitize(&mut self) {
        self.speed = within(self.speed, SPEED, 1.0);
        self.brightness = within(self.brightness, 0.0..=1.0, 1.0);
    }
}

impl Lighting {
    /// How the selected effect plays.
    pub fn now(&self) -> Playback {
        self.playback.get(&self.effect).copied().unwrap_or(self.usual)
    }

    fn sanitize(&mut self) {
        self.usual.sanitize();
        self.playback.values_mut().for_each(Playback::sanitize);
    }

    /// Changes how the selected effect plays, and no other. What is usual is not stored.
    pub fn play(&mut self, mut playback: Playback) {
        playback.sanitize();
        if playback == self.usual {
            self.playback.remove(&self.effect);
        } else {
            self.playback.insert(self.effect.clone(), playback);
        }
    }
}

impl DevicePrefs {
    /// How many LEDs a zone has, by what the user set where the hardware cannot tell.
    pub fn leds(&self, zone: &Zone) -> usize {
        match (zone.resizable_to, self.zones.get(&zone.id).and_then(|z| z.leds)) {
            (Some(most), Some(count)) => count.min(most),
            _ => zone.leds.len(),
        }
    }

    pub fn sanitize(&mut self) {
        self.brightness = within(self.brightness, 0.0..=1.0, 1.0);
        self.gamma = within(self.gamma, GAMMA, 1.0);
        for g in &mut self.gain {
            *g = within(*g, 0.0..=1.0, 1.0);
        }
    }
}

impl Config {
    /// Brings hand-edited or older values back into range.
    pub fn sanitize(&mut self) {
        self.version = VERSION;
        self.lighting.sanitize();
        self.settings.fps = self.settings.fps.clamp(*FPS.start(), *FPS.end());
        self.devices.values_mut().for_each(DevicePrefs::sanitize);
        for profile in self.other_profiles.values_mut() {
            profile.lighting.sanitize();
            for device in profile.devices.values_mut() {
                device.brightness = within(device.brightness, 0.0..=1.0, 1.0);
            }
        }
        if self.profile.trim().is_empty() {
            self.profile = FIRST_PROFILE.into();
        }
        // The one in use is not also among the others.
        self.other_profiles.remove(&self.profile);
    }

    /// The names of all profiles, the one in use among them, in alphabetical order.
    pub fn profiles(&self) -> Vec<String> {
        let mut names: Vec<String> = self.other_profiles.keys().cloned().collect();
        names.push(self.profile.clone());
        names.sort_by_cached_key(|n| n.to_lowercase());
        names
    }

    /// A profile's name as it is stored, whichever way its letters are cased.
    fn find_profile(&self, name: &str) -> Option<String> {
        let wanted = name.trim().to_lowercase();
        self.profiles().into_iter().find(|n| n.to_lowercase() == wanted)
    }

    fn new_profile_name(&self, name: &str, except: Option<&str>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a profile needs a name".into());
        }
        if name.chars().count() > PROFILE_NAME || name.chars().any(char::is_control) {
            return Err(format!("a profile's name has at most {PROFILE_NAME} characters"));
        }
        match self.find_profile(name).filter(|n| Some(n.as_str()) != except) {
            Some(taken) => Err(format!("there is already a profile named {taken}")),
            None => Ok(name.into()),
        }
    }

    /// What the profile in use holds now.
    fn current_profile(&self) -> Profile {
        let device =
            |p: &DevicePrefs| ProfileDevice { enabled: p.enabled, brightness: p.brightness };
        Profile {
            lighting: self.lighting.clone(),
            devices: self.devices.iter().map(|(id, p)| (id.clone(), device(p))).collect(),
        }
    }

    /// Starts a profile that is the same as the one in use, and uses it.
    pub fn add_profile(&mut self, name: &str) -> Result<(), String> {
        let name = self.new_profile_name(name, None)?;
        let before = self.current_profile();
        self.other_profiles.insert(std::mem::replace(&mut self.profile, name), before);
        Ok(())
    }

    /// Uses another profile. Devices it does not know stay as they are.
    pub fn use_profile(&mut self, name: &str) -> Result<(), String> {
        let name = self.find_profile(name).ok_or("there is no such profile")?;
        let Some(next) = self.other_profiles.remove(&name) else { return Ok(()) };
        let before = self.current_profile();
        self.other_profiles.insert(std::mem::replace(&mut self.profile, name), before);
        self.lighting = next.lighting;
        self.lighting.paused = false;
        for (id, device) in next.devices {
            if let Some(prefs) = self.devices.get_mut(&id) {
                (prefs.enabled, prefs.brightness) = (device.enabled, device.brightness);
            }
        }
        Ok(())
    }

    /// Gives the profile in use another name.
    pub fn rename_profile(&mut self, name: &str) -> Result<(), String> {
        self.profile = self.new_profile_name(name, Some(&self.profile))?;
        Ok(())
    }

    /// Deletes a profile. The one in use cannot be deleted.
    pub fn delete_profile(&mut self, name: &str) -> Result<(), String> {
        let name = self.find_profile(name).ok_or("there is no such profile")?;
        match self.other_profiles.remove(&name) {
            Some(_) => Ok(()),
            None => Err("the profile in use cannot be deleted; switch to another first".into()),
        }
    }

    /// Forgets what every profile has for an effect that is gone.
    pub fn forget_effect(&mut self, effect: &str) {
        let others = self.other_profiles.values_mut().map(|p| &mut p.lighting);
        for lighting in others.chain([&mut self.lighting]) {
            lighting.parameters.remove(effect);
            lighting.playback.remove(effect);
        }
    }

    /// Loads the file, or starts from defaults. A file that cannot be used is copied aside first,
    /// so nothing the user had is lost. The second value says what went wrong, if anything did.
    pub fn load(path: &Path) -> (Config, Option<String>) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Config::default(), None),
            Err(e) => return (Config::default(), Some(format!("cannot read settings: {e}"))),
        };
        let aside = |why: String| {
            let backup = path.with_extension("backup.json");
            Some(match std::fs::copy(path, &backup) {
                Ok(_) => format!("{why}; the old file is kept as {}", backup.display()),
                Err(e) => format!("{why}; it could not be backed up: {e}"),
            })
        };
        match serde_json::from_slice::<Config>(&bytes) {
            Ok(mut config) => {
                let newer = config.version > VERSION;
                let note = newer.then(|| aside("settings come from a newer version".into()));
                config.sanitize();
                (config, note.flatten())
            }
            Err(e) => (Config::default(), aside(format!("settings are damaged ({e})"))),
        }
    }

    /// Replaces the file in one step: a crash leaves either the old file or the new one.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        write_atomic(path, &bytes)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("conjure-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("config.json")
    }

    #[test]
    fn saves_and_loads() {
        let path = scratch("round-trip");
        let mut config = Config::default();
        config.lighting.play(Playback { speed: 2.5, ..Default::default() });
        config.devices.insert("a".into(), DevicePrefs { enabled: true, ..Default::default() });
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config, None));
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn each_effect_plays_in_its_own_way() {
        // As older versions wrote it, with one brightness for all effects.
        let old = r#"{"effect":"a","speed":2.0,"brightness":0.5,"reverse":true}"#;
        let mut lighting: Lighting = serde_json::from_str(old).unwrap();
        let usual = Playback { speed: 2.0, brightness: 0.5, reverse: true };
        assert_eq!(lighting.now(), usual);
        let own = Playback { speed: 1.0, brightness: 0.8, reverse: false };
        lighting.play(own);
        lighting = serde_json::from_str(&serde_json::to_string(&lighting).unwrap()).unwrap();
        assert_eq!(lighting.now(), own);
        lighting.effect = "b".into();
        assert_eq!(lighting.now(), usual, "others stay as they were");
        lighting.effect = "a".into();
        lighting.play(usual);
        assert!(lighting.playback.is_empty());
    }

    #[test]
    fn profiles_keep_their_own_lighting_and_devices() {
        let mut config = Config::default();
        let on = DevicePrefs { enabled: true, gamma: 2.2, ..Default::default() };
        config.devices.insert("fans".into(), on);
        config.add_profile(" Night ").unwrap();
        assert_eq!(config.profiles(), ["Default", "Night"]);
        assert_eq!(config.profile, "Night");
        config.lighting.effect = "dim".into();
        config.lighting.paused = true;
        let fans = config.devices.get_mut("fans").unwrap();
        (fans.enabled, fans.gamma) = (false, 1.8);
        // One the other profile has never seen.
        config.devices.insert("lamp".into(), DevicePrefs { enabled: true, ..Default::default() });

        config.use_profile("default").unwrap();
        assert_eq!(config.lighting, Lighting::default());
        assert!(config.devices["fans"].enabled);
        assert_eq!(config.devices["fans"].gamma, 1.8, "about the hardware, not the profile");
        assert!(config.devices["lamp"].enabled, "left as it was");
        config.devices.remove("lamp");
        config.sanitize();

        config.use_profile("Night").unwrap();
        assert_eq!(config.lighting.effect, "dim");
        assert!(!config.lighting.paused, "switching starts the lighting");
        assert!(!config.devices["fans"].enabled);
        assert!(!config.devices.contains_key("lamp"), "a forgotten device stays forgotten");
        config.use_profile("Night").unwrap();
        assert_eq!(config.lighting.effect, "dim", "already in use");
    }

    #[test]
    fn profile_names_are_checked() {
        let mut config = Config::default();
        config.add_profile("Night").unwrap();
        for bad in ["", "  ", "night", "DEFAULT", "a\nb", &"x".repeat(41)] {
            assert!(config.add_profile(bad).is_err(), "{bad:?}");
        }
        assert!(config.rename_profile("default").is_err());
        config.rename_profile("NIGHT").unwrap();
        assert_eq!(config.profiles(), ["Default", "NIGHT"]);
        assert!(config.delete_profile("night").is_err(), "it is in use");
        assert!(config.use_profile("Gaming").is_err());
        config.delete_profile("Default").unwrap();
        assert_eq!(config.profiles(), ["NIGHT"]);
    }

    #[test]
    fn leds_are_counted_as_the_user_set_them() {
        let mut header = Zone::strip("h", "Header", 0, 0.5);
        header.resizable_to = Some(120);
        let mut prefs = DevicePrefs::default();
        assert_eq!(prefs.leds(&header), 0);
        for (set, counted) in [(12, 12), (500, 120)] {
            prefs.zones.insert("h".into(), ZonePrefs { leds: Some(set), ..Default::default() });
            assert_eq!(prefs.leds(&header), counted);
        }
        assert_eq!(prefs.leds(&Zone::strip("logo", "Logo", 3, 0.5)), 3);
    }

    #[test]
    fn missing_file_is_not_a_problem() {
        assert_eq!(Config::load(&scratch("missing")), (Config::default(), None));
    }

    #[test]
    fn damaged_file_is_kept_aside() {
        let path = scratch("damaged");
        write_atomic(&path, b"{ \"version\": 1, \"ligh").unwrap();
        let (config, problem) = Config::load(&path);
        assert_eq!(config, Config::default());
        assert!(problem.unwrap().contains("damaged"));
        assert!(path.with_extension("backup.json").exists());
    }

    #[test]
    fn older_and_out_of_range_values_are_repaired() {
        let path = scratch("older");
        write_atomic(&path, br#"{"lighting":{"speed":900},"devices":{"a":{"gamma":-1}}}"#).unwrap();
        let (config, problem) = Config::load(&path);
        assert_eq!(problem, None);
        assert_eq!(config.lighting.now().speed, 4.0);
        assert_eq!(config.devices["a"].gamma, 0.5);
        assert!(!config.devices["a"].enabled, "a device is never enabled by default");
        assert_eq!(config.version, VERSION);
    }
}
