//! What the window shows, and what its controls do.
//!
//! A control changes the local copy at once and sends the engine a request. Answers that were on
//! their way before the request was carried out are ignored, so nothing jumps back.

use crate::editor::{self, Editor};
use crate::finder::{Finder, Next};
use crate::link::{Draft, Link, Message, News};
use crate::preview::{Preview, swatch};
use rexf::Value;
use rgb_core::config::{DevicePrefs, Playback, Settings};
use rgb_core::hardware::Hardware;
use rgb_core::ipc::*;
use rgb_core::*;
use rgb_platform_windows::update::{self, Release};
use rune::{ColorScheme, Pixels, TextEdit, Tx, tok::motion};
use rune_kit::Hsv;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The effect for the colors of a picture.
const IMAGE: &str = "org.conjurergb.image";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Lighting,
    Devices,
    Settings,
}

/// A list of colors that can be changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Colors {
    /// Of this parameter of the current effect.
    Parameter(String),
    /// Of this layer of the effect in the editor.
    Layer(usize),
}

/// The colour being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColorTarget {
    /// One of several colors; a single one is a list of one.
    Stop(Colors, usize),
    Lifecycle(Moment, Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Exit,
    Shutdown,
    Sleep,
}

pub struct ColorEdit {
    pub target: ColorTarget,
    pub hsv: Hsv,
    pub hex: TextEdit,
}

/// A profile's name being typed.
pub struct Naming {
    /// Whether it is for the profile in use, not a new one.
    pub rename: bool,
    pub text: TextEdit,
}

/// A hardware report being put together.
pub struct Reporting {
    /// What there is to report. `None` until the engine has looked.
    pub hardware: Option<Box<Hardware>>,
    /// Ids of the devices it is about.
    pub about: Vec<String>,
    pub note: TextEdit,
    /// Whether devices may be asked about their lights.
    pub ask: bool,
    pub recording: Option<PathBuf>,
    pub saving: bool,
}

impl Reporting {
    /// A recording is of one device, and only USB can be recorded.
    pub fn can_be_recorded(&self) -> bool {
        let Some(hardware) = &self.hardware else { return false };
        matches!(self.about.as_slice(), [id] if hardware.device(id).is_some())
    }

    /// Whether it says what it is about.
    pub fn is_ready(&self) -> bool {
        let described = !self.about.is_empty() || !self.note.text.trim().is_empty();
        self.hardware.is_some() && described && !self.saving
    }

    pub fn file_name(&self) -> String {
        let about = match self.about.as_slice() {
            [] => "other".into(),
            [id] => id.to_lowercase().replace([':', ' '], "-"),
            several => format!("{}-devices", several.len()),
        };
        format!("conjure-hardware-{about}.json")
    }
}

/// What is known about a newer version.
pub enum Update {
    Unknown,
    Checking,
    /// This is the newest one.
    None,
    Found(Release),
    /// It is being loaded; how much is there, in percent.
    Loading(Release, u8),
}

/// An effect that was just made and is to be edited.
struct Starting {
    /// Its id, once the engine has told it.
    effect: Option<String>,
    /// How the effect it is a copy of is played.
    playback: Option<Playback>,
}

pub enum Engine {
    Connecting,
    Connected,
    Lost(String),
}

pub struct Notice {
    pub text: String,
    pub bad: bool,
    until: Instant,
}

pub struct State {
    pub page: Page,
    pub status: Status,
    pub effects: Vec<EffectEntry>,
    pub engine: Engine,
    pub selected: Option<String>,
    /// Key of the open menu.
    pub open: Option<String>,
    pub color: Option<ColorEdit>,
    pub editor: Option<Editor>,
    starting: Option<Starting>,
    /// Device waiting for the user to accept an experimental driver.
    pub confirm: Option<String>,
    pub deleting: Option<String>,
    pub naming: Option<Naming>,
    pub deleting_profile: Option<String>,
    /// The search for the number of LEDs on a header.
    pub finder: Option<Finder>,
    pub reporting: Option<Reporting>,
    pub notice: Option<Notice>,
    pub dropping: bool,
    pub preview: Preview,
    pub link: Option<Link>,
    /// Apps whose sound could be followed, as of when the menu was last opened.
    pub sound_apps: Vec<SoundApp>,
    /// A still picture of each effect, by id.
    pub swatches: BTreeMap<String, Pixels>,
    /// Windows is asking for permission to close ASUS's lighting service.
    pub asking_aura: bool,
    pub update: Update,
    /// Whether this copy can be replaced by an installer.
    pub installed: bool,
    /// The user is asked whether to install the newer version.
    pub confirm_update: bool,
    sent: u64,
}

impl Default for State {
    fn default() -> Self {
        State {
            page: Page::Lighting,
            status: Status {
                protocol: PROTOCOL,
                version: env!("CARGO_PKG_VERSION").into(),
                revision: 0,
                effects_revision: 0,
                lighting: Default::default(),
                time: 0.0,
                settings: Settings::default(),
                profile: config::FIRST_PROFILE.into(),
                profiles: vec![config::FIRST_PROFILE.into()],
                devices: Vec::new(),
                conflicts: Vec::new(),
                aura: false,
                scanning: true,
                live: None,
                notice: None,
            },
            effects: Vec::new(),
            engine: Engine::Connecting,
            selected: None,
            open: None,
            color: None,
            editor: None,
            starting: None,
            confirm: None,
            deleting: None,
            naming: None,
            deleting_profile: None,
            finder: None,
            reporting: None,
            notice: None,
            dropping: false,
            preview: Preview::new(),
            link: None,
            sound_apps: Vec::new(),
            swatches: BTreeMap::new(),
            asking_aura: false,
            update: Update::Unknown,
            installed: update::can_install(),
            confirm_update: false,
            sent: 0,
        }
    }
}

impl State {
    fn send(&mut self, request: Request) {
        self.sent += 1;
        if let Some(link) = &self.link {
            link.send(Message::Send(self.sent, request));
        }
    }

    /// Takes in news from the engine. Returns whether anything visible changed.
    pub fn hear(&mut self, news: News, tx: &mut Tx) -> bool {
        match news {
            News::Status { status, seen } => {
                if seen < self.sent {
                    return false;
                }
                let connected = matches!(self.engine, Engine::Connected);
                if status.protocol != PROTOCOL {
                    self.engine = Engine::Lost(
                        "The running engine is a different version. Quit it first.".into(),
                    );
                    return true;
                }
                self.engine = Engine::Connected;
                if matches!(self.update, Update::Unknown)
                    && !connected
                    && status.settings.check_updates
                {
                    self.check_update(false);
                }
                let same = connected
                    && status.revision == self.status.revision
                    && status.effects_revision == self.status.effects_revision;
                let rate = if status.lighting.paused { 0.0 } else { status.lighting.now().speed };
                self.preview.sync(status.time, rate);
                self.preview.set_live(status.live.clone());
                let shown = |l: &Option<Live>| {
                    let l = l.as_ref()?;
                    let rounded = [l.gpu_temperature, l.cpu_power].map(|v| v.map(f32::round));
                    Some((rounded, l.cover.is_empty(), l.problem.clone()))
                };
                let reading = shown(&self.status.live) != shown(&status.live);
                // The engine ends the search when nobody answers for a while or the device goes
                // away, and may refuse to start it.
                let lit = |f: &Finder| {
                    let device = status.devices.iter().find(|d| d.info.id == f.device);
                    device.is_some_and(|d| d.only.is_some())
                };
                let ended = self.finder.take_if(|f| !lit(f)).is_some();
                if ended && self.notice.is_none() {
                    self.say("The LED finder has ended", false, tx);
                }
                if same {
                    // Only the clock, the write counters and the readings moved.
                    self.status = *status;
                    return ended || reading;
                }
                let before = std::mem::replace(&mut self.status, *status);
                if before.settings.appearance != self.status.settings.appearance || !connected {
                    apply_appearance(self.status.settings.appearance, tx);
                }
                if before.lighting != self.status.lighting || !connected {
                    self.load_preview();
                }
                if before.lighting.parameters != self.status.lighting.parameters {
                    self.draw_swatches();
                }
                // Another effect may have been chosen elsewhere.
                self.editor.take_if(|e| e.effect != self.status.lighting.effect);
                self.start_editing();
                self.keep_selection();
                self.show_device();
            }
            News::Effects(effects) => {
                self.effects = effects;
                // What is in the editor is newer.
                self.editor.take_if(|e| {
                    let entry = self.effects.iter_mut().find(|known| known.id == e.effect);
                    entry.map(|entry| entry.document.clone_from(&e.document)).is_none()
                });
                self.draw_swatches();
                self.load_preview();
            }
            News::Imported { effect, .. } if self.starting.is_some() => {
                self.starting.iter_mut().for_each(|s| s.effect = Some(effect.clone()));
            }
            News::Imported { warnings, .. } => {
                let text = match warnings.first() {
                    None => "Effect imported".to_string(),
                    Some(w) => format!("Effect imported. {w}"),
                };
                self.say(text, false, tx);
            }
            News::SoundApps(apps) => {
                self.sound_apps = apps;
            }
            News::Picture { effect, target, colors } => {
                return self.take_picture(&effect, &target, colors, tx);
            }
            News::Report(report) => {
                tx.copy(report);
                self.say("Report copied to the clipboard", false, tx);
            }
            News::AuraAllowed { on, result } => {
                self.asking_aura = false;
                match result {
                    Ok(()) if on => self.update_settings(|v| v.close_aura = true),
                    Ok(()) => {}
                    Err(e) if on => self.say(e, true, tx),
                    Err(e) => {
                        let text = format!("It is off, but the permission is still there. {e}");
                        self.say(text, false, tx);
                    }
                }
            }
            News::Hardware(Ok(hardware)) => {
                let Some(r) = &mut self.reporting else { return false };
                // A device picked in the list may go by another id here, or not be there.
                r.about.retain(|id| hardware.subjects().iter().any(|(known, ..)| known == id));
                r.hardware = Some(hardware);
            }
            News::Hardware(Err(e)) => {
                self.reporting = None;
                self.say(format!("The hardware could not be listed: {e}"), true, tx);
            }
            News::ReportSaved(Ok(())) => {
                self.reporting.take_if(|r| r.saving);
                self.say("Hardware report saved", false, tx);
            }
            News::ReportSaved(Err(e)) => {
                self.reporting.iter_mut().for_each(|r| r.saving = false);
                self.say(format!("The report was not saved: {e}"), true, tx);
            }
            News::Update { asked, result } => match result {
                Ok(Some(release)) => self.update = Update::Found(release),
                Ok(None) => {
                    self.update = Update::None;
                    if asked {
                        self.say("This is the newest version", false, tx);
                    }
                }
                Err(e) => {
                    self.update = Update::Unknown;
                    // Being offline is nothing to complain about.
                    if asked {
                        self.say(format!("Could not look for updates: {e}"), true, tx);
                    }
                }
            },
            News::UpdateLoaded(percent) => {
                if let Update::Loading(_, loaded) = &mut self.update {
                    *loaded = percent;
                }
            }
            News::UpdateStarted(Ok(())) => {
                self.close();
                tx.quit();
            }
            News::UpdateStarted(Err(e)) => {
                if let Update::Loading(release, _) = &self.update {
                    self.update = Update::Found(release.clone());
                }
                self.say(format!("The update was not installed: {e}"), true, tx);
            }
            News::Problem(message) => {
                self.starting = None;
                let mut text = message;
                if let Some(first) = text.get_mut(0..1) {
                    first.make_ascii_uppercase();
                }
                self.say(text, true, tx);
            }
            News::Lost(why) => {
                self.engine = Engine::Lost(why);
                self.status.devices.clear();
            }
        }
        true
    }

    pub fn say(&mut self, text: impl Into<String>, bad: bool, tx: &mut Tx) {
        const SHOWN: Duration = Duration::from_secs(6);
        self.notice = Some(Notice { text: text.into(), bad, until: Instant::now() + SHOWN });
        tx.wake_after(SHOWN);
    }

    /// Runs with every frame. Returns whether the view has to be rebuilt.
    pub fn tick(&mut self, tx: &mut Tx) -> bool {
        self.preview.set_window_shown(tx.window_visible());
        let named = self.take_name();
        self.notice.take_if(|n| n.until <= Instant::now()).is_some() || named
    }

    pub fn is_connected(&self) -> bool {
        matches!(self.engine, Engine::Connected)
    }

    pub fn start_engine(&mut self) {
        self.engine = Engine::Connecting;
        if let Some(link) = &self.link {
            link.send(Message::Start);
        }
    }

    pub fn go(&mut self, page: Page) {
        self.stop_finding();
        self.stop_testing();
        self.naming = None;
        self.reporting = None;
        self.page = page;
        self.open = None;
        self.color = None;
        self.keep_selection();
        self.preview.show_stage(page == Page::Lighting);
        self.show_device();
    }

    // Lighting

    pub fn effect(&self, id: &str) -> Option<&EffectEntry> {
        self.effects.iter().find(|e| e.id == id)
    }

    pub fn current(&self) -> Option<&EffectEntry> {
        self.effect(&self.status.lighting.effect)
    }

    /// Redraws the preview from the current effect and its values.
    pub fn load_preview(&self) {
        let lighting = &self.status.lighting;
        if let Some(effect) = self.current() {
            let none = rexf::Values::new();
            let values = lighting.parameters.get(&effect.id).unwrap_or(&none);
            self.preview.set_effect(&effect.document, values, lighting.now().reverse);
        }
        self.preview.set_brightness(lighting.now().brightness);
    }

    pub fn draw_swatches(&mut self) {
        let (none, chosen) = (rexf::Values::new(), &self.status.lighting.parameters);
        let draw = |e: &EffectEntry| {
            (e.id.clone(), swatch(&e.document, chosen.get(&e.id).unwrap_or(&none)))
        };
        self.swatches = self.effects.iter().map(draw).collect();
    }

    pub fn find_sound_apps(&mut self) {
        self.send(Request::SoundApps);
    }

    pub fn change(&mut self, change: LightingChange) {
        let lighting = &mut self.status.lighting;
        let restart = change.effect.as_ref().is_some_and(|e| *e != lighting.effect);
        change.apply(lighting);
        if change.effect.is_some() {
            self.color = None;
            self.open = None;
        }
        self.load_preview();
        if restart {
            self.preview.restart();
        }
        self.send(Request::SetLighting { change });
    }

    pub fn value(&self, parameter: &rexf::Parameter) -> Value {
        let lighting = &self.status.lighting;
        let set = lighting.parameters.get(&lighting.effect).and_then(|v| v.get(&parameter.id));
        set.cloned().unwrap_or_else(|| parameter.default_value())
    }

    /// What the current effect follows.
    pub fn senses(&self) -> Vec<rgb_core::Sense> {
        let values = self.status.lighting.parameters.get(&self.status.lighting.effect);
        let none = rexf::Values::new();
        self.current()
            .map(|e| rgb_effects::senses(&e.document, values.unwrap_or(&none)))
            .unwrap_or_default()
    }

    /// Whether anything about the current effect has been changed.
    pub fn is_customized(&self) -> bool {
        let lighting = &self.status.lighting;
        lighting.parameters.get(&lighting.effect).is_some_and(|v| !v.is_empty())
            || lighting.playback.contains_key(&lighting.effect)
    }

    pub fn set_parameter(&mut self, parameter: &str, value: Option<Value>) {
        let effect = self.status.lighting.effect.clone();
        let default = self.current().and_then(|e| {
            e.document.parameters.iter().find(|p| p.id == parameter).map(|p| p.default_value())
        });
        let stored = self.status.lighting.parameters.entry(effect.clone()).or_default();
        match value.clone().filter(|v| Some(v) != default.as_ref()) {
            Some(value) => stored.insert(parameter.into(), value),
            None => stored.remove(parameter),
        };
        let stored = stored.clone();
        if let Some(e) = self.effect(&effect) {
            let picture = swatch(&e.document, &stored);
            self.swatches.insert(effect.clone(), picture);
        }
        self.load_preview();
        self.send(Request::SetParameter { effect, parameter: parameter.into(), value });
    }

    /// Undoes every change to the current effect.
    pub fn reset_effect(&mut self) {
        self.color = None;
        let set = self.status.lighting.parameters.get(&self.status.lighting.effect);
        let ids: Vec<String> = set.map(|v| v.keys().cloned().collect()).unwrap_or_default();
        ids.iter().for_each(|id| self.set_parameter(id, None));
        if self.status.lighting.playback.contains_key(&self.status.lighting.effect) {
            let Playback { speed, brightness, reverse } = self.status.lighting.usual;
            self.change(LightingChange {
                speed: Some(speed),
                brightness: Some(brightness),
                reverse: Some(reverse),
                ..Default::default()
            });
        }
    }

    /// The stops of a palette or colour parameter.
    pub fn stops(&self, of: &Colors) -> Vec<rexf::Stop> {
        let id = match of {
            Colors::Parameter(id) => id,
            Colors::Layer(layer) => {
                let editor = self.editor.as_ref();
                return editor.and_then(|e| editor::stops(&e.document, *layer)).unwrap_or_default();
            }
        };
        let parameter =
            self.current().and_then(|e| e.document.parameters.iter().find(|p| p.id == *id));
        match parameter.map(|p| self.value(p)) {
            Some(Value::Stops(stops)) => stops,
            Some(Value::Text(color)) => {
                color.parse().map(|c: rexf::Color| vec![c.into()]).unwrap_or_default()
            }
            _ => Vec::new(),
        }
    }

    pub fn set_stops(&mut self, of: &Colors, stops: Vec<rexf::Stop>) {
        let id = match of {
            Colors::Parameter(id) => id,
            Colors::Layer(layer) => {
                let layer = *layer;
                return self.edit(&format!("colors {layer}"), |d| {
                    editor::set_stops(d, layer, stops);
                });
            }
        };
        let single = self.current().is_some_and(|e| {
            e.document
                .parameters
                .iter()
                .any(|p| p.id == *id && matches!(p.kind, rexf::ParameterKind::Color { .. }))
        });
        let value = match (single, stops.first()) {
            (true, Some(stop)) => Value::Text(stop.color.to_string()),
            _ => Value::Stops(stops),
        };
        self.set_parameter(id, Some(value));
    }

    /// Adds a stop after `index`, or removes the one there. Pinned positions no longer fit
    /// either way, so the stops are spread evenly again.
    pub fn insert_stop(&mut self, of: &Colors, index: usize) {
        let mut stops = self.stops(of);
        let Some(stop) = stops.get(index).copied() else { return };
        stops.insert(index + 1, stop);
        stops.iter_mut().for_each(|s| s.at = None);
        self.set_stops(of, stops);
        self.edit_color(ColorTarget::Stop(of.clone(), index + 1));
    }

    pub fn remove_stop(&mut self, of: &Colors, index: usize) {
        let mut stops = self.stops(of);
        if index < stops.len() {
            stops.remove(index);
            stops.iter_mut().for_each(|s| s.at = None);
            let next = index.min(stops.len().saturating_sub(1));
            self.set_stops(of, stops);
            self.edit_color(ColorTarget::Stop(of.clone(), next));
        }
    }

    pub fn move_stop(&mut self, of: &Colors, from: usize, to: usize) {
        let mut stops = self.stops(of);
        if from < stops.len() && to < stops.len() {
            // Positions stay where they are; the colours trade places.
            let (a, b) = (stops[from].color, stops[to].color);
            (stops[from].color, stops[to].color) = (b, a);
            self.set_stops(of, stops);
            self.edit_color(ColorTarget::Stop(of.clone(), to));
        }
    }

    /// The colors that a picture can fill, and how many there can be: those of the selected layer,
    /// or the first list of the current effect, unless `wanted` names others.
    fn colors_for_picture(&self, wanted: Option<&Colors>) -> Option<(Colors, (usize, usize))> {
        let several =
            |colors: Colors, range: (usize, usize)| (range.1 > 1).then_some((colors, range));
        if let Some(editor) = &self.editor {
            let layer = match wanted {
                Some(Colors::Layer(layer)) => *layer,
                _ => editor.layer,
            };
            return several(Colors::Layer(layer), editor::stops_range(&editor.document, layer));
        }
        let document = &self.current()?.document;
        document.parameters.iter().find_map(|p| {
            let own = Colors::Parameter(p.id.clone());
            if rgb_effects::is_live(document, &p.id) || wanted.is_some_and(|w| *w != own) {
                return None;
            }
            match &p.kind {
                rexf::ParameterKind::Palette { min_stops, max_stops, .. } => {
                    several(own, (min_stops.unwrap_or(1), max_stops.unwrap_or(usize::MAX)))
                }
                _ => None,
            }
        })
    }

    /// Takes colors from a picture. Without a list to put them in, for the first there is; an
    /// effect that has none gives way to Image.
    pub fn use_picture(&mut self, path: &std::path::Path, wanted: Option<&Colors>) {
        let none = self.editor.is_none() && self.colors_for_picture(wanted).is_none();
        if none && self.effect(IMAGE).is_some() {
            self.change(LightingChange { effect: Some(IMAGE.into()), ..Default::default() });
        }
        if let (Some((target, count)), Some(link)) = (self.colors_for_picture(wanted), &self.link) {
            link.read_picture(path.into(), self.status.lighting.effect.clone(), target, count);
        }
    }

    /// Whether the picture was for the effect that is still playing.
    fn take_picture(
        &mut self,
        effect: &str,
        target: &Colors,
        colors: Result<Vec<rexf::Color>, String>,
        tx: &mut Tx,
    ) -> bool {
        let editing = matches!(target, Colors::Layer(_));
        if self.status.lighting.effect != effect || self.editor.is_some() != editing {
            return false;
        }
        match colors {
            Ok(colors) if colors.is_empty() => {
                self.say("All of this picture is transparent", true, tx);
            }
            Ok(colors) => {
                self.color = None;
                self.set_stops(target, colors.into_iter().map(rexf::Stop::from).collect());
            }
            Err(e) => self.say(format!("This picture was not read: {e}"), true, tx),
        }
        true
    }

    // Colours

    fn target_color(&self, target: &ColorTarget) -> Option<Rgb> {
        match target {
            ColorTarget::Stop(of, index) => {
                self.stops(of).get(*index).map(|s| s.color.to_rgb8().into())
            }
            ColorTarget::Lifecycle(moment, device) => {
                match self.action(*moment, device.as_deref()) {
                    Some(ExitAction::StaticColor { color }) => Some(color),
                    _ => None,
                }
            }
        }
    }

    pub fn edit_color(&mut self, target: ColorTarget) {
        self.color = self.target_color(&target).map(|c| ColorEdit {
            target,
            hsv: Hsv::from_color(rune::Color::srgb_u8(c.r, c.g, c.b)),
            hex: TextEdit::new(c.to_string().as_str()),
        });
    }

    pub fn toggle_color(&mut self, target: ColorTarget) {
        if self.color.as_ref().is_some_and(|c| c.target == target) {
            self.color = None;
        } else {
            self.edit_color(target);
        }
    }

    pub fn pick(&mut self, hsv: Hsv) {
        let Some(edit) = &mut self.color else { return };
        edit.hsv = hsv;
        let target = edit.target.clone();
        let Ok(color) = hsv.to_color().hex().parse::<Rgb>() else { return };
        match target {
            ColorTarget::Stop(of, index) => {
                let mut stops = self.stops(&of);
                if let Some(stop) = stops.get_mut(index) {
                    stop.color = rexf::Color::from_rgb8([color.r, color.g, color.b]);
                    self.set_stops(&of, stops);
                }
            }
            ColorTarget::Lifecycle(moment, device) => {
                self.set_action(moment, device.as_deref(), Some(ExitAction::StaticColor { color }));
            }
        }
    }

    // Effects as files

    pub fn import(&mut self, path: &std::path::Path, tx: &mut Tx) {
        // Larger files are refused before they are read into memory.
        let size = std::fs::metadata(path).map(|m| m.len());
        let source = match size {
            Ok(n) if n > rexf::MAX_BYTES as u64 => {
                Err("the file is too large for an effect".into())
            }
            Ok(_) => std::fs::read_to_string(path).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        // Checking here gives the full list of problems before anything is sent.
        match source.and_then(|s| match rexf::Document::from_json(&s) {
            Ok(_) => Ok(s),
            Err(e) => Err(e.to_string()),
        }) {
            Ok(source) => self.send(Request::ImportEffect { source, select: true }),
            Err(e) => self.say(format!("This file cannot be imported: {e}"), true, tx),
        }
    }

    /// The current effect with the values picked for it as its new defaults.
    pub fn export(&self) -> Option<(String, String)> {
        let document = self.as_it_is()?;
        Some((document.metadata.name.clone(), document.to_json()))
    }

    /// The current effect with what was chosen for its parameters as their defaults.
    fn as_it_is(&self) -> Option<rexf::Document> {
        let effect = self.current()?;
        let mut document = effect.document.clone();
        let values: Vec<Value> = document.parameters.iter().map(|p| self.value(p)).collect();
        for (parameter, value) in document.parameters.iter_mut().zip(values) {
            use rexf::ParameterKind as Kind;
            match (&mut parameter.kind, value) {
                (Kind::Number { default, .. }, Value::Number(v)) => *default = v,
                (Kind::Boolean { default }, Value::Boolean(v)) => *default = v,
                (Kind::Choice { default, .. }, Value::Text(v)) => *default = v,
                (Kind::Color { default }, Value::Text(v)) => {
                    *default = v.parse().unwrap_or(*default);
                }
                (Kind::Palette { default, .. }, Value::Stops(v)) => *default = v,
                _ => {}
            }
        }
        if document != effect.document {
            // It is no longer the effect that id names.
            document.metadata.id = None;
        }
        Some(document)
    }

    // The editor

    /// Makes an effect to start from, and edits it.
    pub fn new_effect(&mut self) {
        self.create(editor::blank("My effect"), None);
    }

    /// Edits the current effect, or a copy if it is built in.
    pub fn edit_effect(&mut self) {
        let Some(mut document) = self.as_it_is() else { return };
        let effect = self.status.lighting.effect.clone();
        if self.current().is_some_and(|e| !e.built_in) {
            self.color = None;
            self.editor = Some(Editor::new(&effect, document));
            return;
        }
        document.metadata.name += " copy";
        document.metadata.id = None;
        let playback = self.status.lighting.playback.get(&effect).cloned();
        self.create(document, playback);
    }

    fn create(&mut self, mut document: rexf::Document, playback: Option<Playback>) {
        let names = self.effects.iter().map(|e| e.document.metadata.name.as_str());
        document.metadata.name = editor::free_name(&document.metadata.name, names);
        self.color = None;
        self.editor = None;
        self.starting = Some(Starting { effect: None, playback });
        self.send(Request::ImportEffect { source: document.to_json(), select: true });
    }

    /// Opens the editor once the engine plays the effect that was made for it.
    fn start_editing(&mut self) {
        let playing = |s: &mut Starting| s.effect.as_ref() == Some(&self.status.lighting.effect);
        let Some(starting) = self.starting.take_if(playing) else { return };
        if let Some(Playback { speed, brightness, reverse }) = starting.playback {
            self.change(LightingChange {
                speed: Some(speed),
                brightness: Some(brightness),
                reverse: Some(reverse),
                ..Default::default()
            });
        }
        self.edit_effect();
    }

    /// Changes the effect in the editor, and with it the preview and the lights.
    pub fn edit(&mut self, control: &str, f: impl FnOnce(&mut rexf::Document)) {
        if self.editor.as_mut().is_some_and(|e| e.change(control, f)) {
            self.show_edited();
        }
    }

    pub fn undo(&mut self) {
        if self.editor.as_mut().is_some_and(Editor::undo) {
            self.color = None;
            self.show_edited();
        }
    }

    pub fn select_layer(&mut self, layer: usize) {
        self.color = None;
        if let Some(editor) = &mut self.editor {
            editor.layer = layer;
        }
    }

    pub fn stop_editing(&mut self) {
        self.take_name();
        self.color = None;
        self.editor = None;
    }

    /// Takes over the name that is being typed. Returns whether it is a new one.
    fn take_name(&mut self) -> bool {
        let Some(editor) = &self.editor else { return false };
        let name = editor.name.text.trim().to_string();
        let new = !name.is_empty() && name != editor.document.metadata.name;
        if new {
            self.edit("name", |d| d.metadata.name = name);
        }
        new
    }

    fn show_edited(&mut self) {
        let Some(editor) = &self.editor else { return };
        let (effect, document) = (editor.effect.clone(), editor.document.clone());
        // The document has these as its defaults.
        self.status.lighting.parameters.remove(&effect);
        self.swatches.insert(effect.clone(), swatch(&document, &rexf::Values::new()));
        let source = document.to_json();
        if let Some(entry) = self.effects.iter_mut().find(|e| e.id == effect) {
            entry.document = document;
        }
        self.load_preview();
        self.send(Request::EditEffect { effect, source });
    }

    pub fn delete_effect(&mut self, id: &str) {
        self.deleting = None;
        self.send(Request::DeleteEffect { effect: id.into() });
    }

    // Devices

    pub fn device(&self, id: &str) -> Option<&DeviceStatus> {
        self.status.devices.iter().find(|d| d.info.id == id)
    }

    fn device_mut(&mut self, id: &str) -> Option<&mut DeviceStatus> {
        self.status.devices.iter_mut().find(|d| d.info.id == id)
    }

    fn keep_selection(&mut self) {
        if self.selected.as_ref().is_none_or(|id| self.device(id).is_none()) {
            self.selected = self.sorted_devices().first().map(|d| d.info.id.clone());
        }
    }

    /// Usable devices first, then by kind and name.
    pub fn sorted_devices(&self) -> Vec<&DeviceStatus> {
        let mut devices: Vec<_> = self.status.devices.iter().collect();
        devices.sort_by_key(|d| {
            (!d.info.is_supported(), d.info.category as u8, d.info.name.to_lowercase())
        });
        devices
    }

    pub fn select(&mut self, id: &str) {
        if self.finder.as_ref().is_some_and(|f| f.device != id) {
            self.stop_finding();
        }
        if self.selected.as_deref() != Some(id) {
            self.stop_testing();
        }
        self.selected = Some(id.into());
        self.reporting = None;
        self.open = None;
        self.color = None;
        self.show_device();
    }

    pub fn show_device(&self) {
        let device = self.selected.as_ref().and_then(|id| self.device(id));
        let device = device.filter(|d| self.page == Page::Devices && !d.info.zones.is_empty());
        let (w, h) = crate::views::devices::PICTURE;
        self.preview.set_device(device.map(|d| (d.info.zones.as_slice(), &d.prefs, w, h)));
    }

    /// Turns a device on or off, asking first when its driver is experimental.
    pub fn toggle_device(&mut self, id: &str) {
        let Some(device) = self.device_mut(id) else { return };
        let enabled = !device.prefs.enabled;
        let experimental = matches!(device.info.support, Support::Experimental { .. });
        if enabled && experimental && !device.prefs.accepted_experimental {
            self.confirm = Some(id.into());
        } else {
            self.set_enabled(id, enabled);
        }
    }

    pub fn accept_experimental(&mut self) {
        if let Some(id) = self.confirm.take() {
            if let Some(device) = self.device_mut(&id) {
                device.prefs.accepted_experimental = true;
            }
            self.set_enabled(&id, true);
        }
    }

    fn set_enabled(&mut self, id: &str, enabled: bool) {
        if let Some(device) = self.device_mut(id) {
            device.prefs.enabled = enabled;
            device.state = if enabled { DeviceState::Starting } else { DeviceState::Off };
            let accept_experimental = device.prefs.accepted_experimental;
            (device.only, device.testing) = (None, None);
            self.finder.take_if(|f| f.device == id);
            let device = id.into();
            self.send(Request::SetDeviceEnabled { device, enabled, accept_experimental });
        }
    }

    pub fn update_prefs(&mut self, id: &str, f: impl FnOnce(&mut DevicePrefs)) {
        let Some(device) = self.device_mut(id) else { return };
        f(&mut device.prefs);
        let prefs = Box::new(device.prefs.clone());
        // The engine shows the effect again when preferences change.
        device.only = None;
        self.finder.take_if(|f| f.device == id);
        self.show_device();
        self.send(Request::SetDevicePrefs { device: id.into(), prefs });
    }

    pub fn identify(&mut self, id: &str) {
        self.send(Request::Identify { device: id.into() });
    }

    /// Shows plain colors on a device in place of the effect; `None` ends that.
    pub fn test_colors(&mut self, id: &str, test: Option<ColorTest>) {
        self.finder.take_if(|f| f.device == id);
        let Some(device) = self.device_mut(id) else { return };
        device.only = None;
        device.testing = test.map(|t| match t {
            ColorTest::All => TestColor::ALL[0],
            ColorTest::Only(color) => color,
        });
        self.send(Request::TestColors { device: id.into(), test });
    }

    fn stop_testing(&mut self) {
        let tested = self.status.devices.iter().filter(|d| d.testing.is_some());
        let tested: Vec<String> = tested.map(|d| d.info.id.clone()).collect();
        tested.iter().for_each(|id| self.test_colors(id, None));
    }

    /// Starts looking for the last LED on a header that takes up to `most`.
    pub fn find_leds(&mut self, id: &str, zone: &str, most: usize) {
        self.stop_finding();
        self.finder = Some(Finder::new(id, zone, most));
        self.light_found();
    }

    /// The user says whether the LED that should be lit is.
    pub fn answer_finder(&mut self, on: bool) {
        match self.finder.as_mut().map(|f| f.answer(on)) {
            Some(Next::Light(_)) => self.light_found(),
            Some(Next::Found(count)) => {
                if let Some(f) = self.finder.take() {
                    self.set_leds(&f.device, &f.zone, count);
                }
            }
            None => {}
        }
    }

    pub fn stop_finding(&mut self) {
        if let Some(f) = self.finder.take() {
            self.show_led(f.device, None);
        }
    }

    fn light_found(&mut self) {
        if let Some(f) = self.finder.clone() {
            self.show_led(f.device, Some(OneLed { zone: f.zone, index: f.led - 1 }));
        }
    }

    fn show_led(&mut self, device: String, led: Option<OneLed>) {
        if let Some(d) = self.device_mut(&device) {
            d.only.clone_from(&led);
            d.testing = None;
        }
        self.send(Request::ShowLed { device, led });
    }

    pub fn set_leds(&mut self, id: &str, zone: &str, count: usize) {
        self.update_prefs(id, |p| p.zones.entry(zone.into()).or_default().leds = Some(count));
    }

    pub fn rescan(&mut self) {
        self.status.scanning = true;
        self.send(Request::Rescan);
    }

    // Hardware reports

    /// Starts a report, on the selected device if that is what `about` names.
    pub fn start_report(&mut self, about: Option<&str>) {
        self.stop_finding();
        self.stop_testing();
        (self.open, self.color) = (None, None);
        let hardware_id = about.and_then(|id| self.device(id)).map(|d| &d.info.hardware_id);
        // `USB 0C45:652F`; the report has it without the kind of connection.
        let id = hardware_id.and_then(|id| id.split_once(' ')).map(|(_, id)| id.to_string());
        self.reporting = Some(Reporting {
            hardware: None,
            about: id.into_iter().collect(),
            note: TextEdit::new(""),
            ask: true,
            recording: None,
            saving: false,
        });
        if let Some(link) = &self.link {
            link.look_at_hardware();
        }
    }

    /// Adds devices to the report, or takes them out of it.
    pub fn report_about(&mut self, ids: &[String], wanted: bool) {
        let Some(r) = &mut self.reporting else { return };
        let before = r.about.clone();
        r.about.retain(|id| !ids.contains(id));
        if wanted {
            r.about.extend_from_slice(ids);
        }
        if r.about != before {
            // It was of the one device that was chosen.
            r.recording = None;
        }
    }

    pub fn save_report(&mut self, path: PathBuf) {
        let Some(r) = self.reporting.as_mut().filter(|r| r.is_ready()) else { return };
        r.saving = true;
        let draft = Draft {
            about: r.about.clone(),
            note: r.note.text.clone(),
            ask: r.ask,
            recording: r.recording.clone(),
        };
        if let Some(link) = &self.link {
            link.save_report(path, draft);
        }
    }

    // Profiles

    pub fn use_profile(&mut self, name: &str) {
        self.stop_finding();
        self.stop_testing();
        self.color = None;
        self.naming = None;
        self.send(Request::UseProfile { name: name.into() });
    }

    /// Asks for a name: another one for the profile in use, or one for a new profile.
    pub fn ask_name(&mut self, rename: bool) {
        let text = if rename { self.status.profile.as_str() } else { "" };
        self.naming = Some(Naming { rename, text: TextEdit::new(text) });
    }

    pub fn save_name(&mut self) {
        // An empty name is not taken; the field stays open.
        let Some(naming) = self.naming.take_if(|n| !n.text.text.trim().is_empty()) else { return };
        let name = naming.text.text.trim().to_string();
        self.send(match naming.rename {
            true => Request::RenameProfile { name },
            false => Request::AddProfile { name },
        });
    }

    pub fn delete_profile(&mut self) {
        if let Some(name) = self.deleting_profile.take() {
            self.send(Request::DeleteProfile { name });
        }
    }

    // Updates

    pub fn check_update(&mut self, asked: bool) {
        if let Some(link) = &self.link {
            self.update = Update::Checking;
            link.check_update(asked);
        }
    }

    /// Asks before installing. A copy that cannot be replaced has to be downloaded by hand.
    pub fn offer_update(&mut self, tx: &mut Tx) {
        if self.installed {
            self.confirm_update = true;
        } else if let Err(e) = tx.open_url(update::PAGE) {
            self.say(format!("The page did not open: {e}"), true, tx);
        }
    }

    pub fn install_update(&mut self) {
        self.confirm_update = false;
        let Update::Found(release) = &self.update else { return };
        let release = release.clone();
        self.update = Update::Loading(release.clone(), 0);
        if let Some(link) = &self.link {
            link.install_update(release);
        }
    }

    // Settings

    pub fn update_settings(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.status.settings);
        self.send(Request::SetSettings { settings: self.status.settings.clone() });
    }

    /// Turning it on waits for the user's answer to Windows; turning it off does not.
    pub fn toggle_close_aura(&mut self) {
        let on = !self.status.settings.close_aura;
        if !on {
            self.update_settings(|v| v.close_aura = false);
        }
        if let Some(link) = &self.link {
            self.asking_aura = true;
            link.allow_aura(on);
        }
    }

    pub fn quit_engine(&mut self) {
        self.send(Request::Quit);
    }

    pub fn copy_report(&mut self) {
        self.send(Request::Diagnostics);
    }

    /// The action for a moment: a device's own, or the general one.
    pub fn action(&self, moment: Moment, device: Option<&str>) -> Option<ExitAction> {
        match device {
            Some(id) => {
                let prefs = &self.device(id)?.prefs;
                match moment {
                    Moment::Exit => prefs.exit,
                    Moment::Shutdown => prefs.shutdown,
                    Moment::Sleep => prefs.sleep,
                }
            }
            None => {
                let all = &self.status.settings.lifecycle;
                Some(match moment {
                    Moment::Exit => all.exit,
                    Moment::Shutdown => all.shutdown,
                    Moment::Sleep => all.sleep,
                })
            }
        }
    }

    /// `None` returns a device to the general behaviour.
    pub fn set_action(&mut self, moment: Moment, device: Option<&str>, action: Option<ExitAction>) {
        match device {
            Some(id) => self.update_prefs(id, |p| match moment {
                Moment::Exit => p.exit = action,
                Moment::Shutdown => p.shutdown = action,
                Moment::Sleep => p.sleep = action,
            }),
            None => {
                let Some(action) = action else { return };
                self.update_settings(|s| match moment {
                    Moment::Exit => s.lifecycle.exit = action,
                    Moment::Shutdown => s.lifecycle.shutdown = action,
                    Moment::Sleep => s.lifecycle.sleep = action,
                });
            }
        }
    }

    /// The window is closing: deliver what is pending, and quit the engine if it is not meant to
    /// run without a window.
    pub fn close(&mut self) {
        self.stop_finding();
        self.stop_testing();
        let quit = self.is_connected() && !self.status.settings.background;
        if let Some(link) = self.link.take() {
            link.finish(quit.then_some(Request::Quit));
        }
    }
}

pub fn apply_appearance(appearance: config::Appearance, tx: &mut Tx) {
    tx.set_color_scheme(match appearance {
        config::Appearance::System => ColorScheme::System,
        config::Appearance::Light => ColorScheme::Light,
        config::Appearance::Dark => ColorScheme::Dark,
    });
    tx.color_motion(motion::CALM);
}
