//! Changing an effect: what the editor can do to a document, without the window.
//!
//! It works on the effect itself, so whatever it has no control for stays as it is.

use crate::preview::swatch;
use rexf::{
    Blend, Color, ColorSource, Document, Easing, Gradient, Keyframe, Layer, LayerKind, Number,
    Palette, PaletteSource, ParameterKind, Shape, Stop, Stops, Track, Values, Wrap,
};
use rune::{Pixels, TextEdit};
use std::time::{Duration, Instant};

const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);
const UNDO: usize = 200;
/// Changes with the same control that follow this closely are undone together.
const TOGETHER: Duration = Duration::from_millis(1200);
/// Colors a list can have here. Files can have more.
pub const MOST_STOPS: usize = 16;

pub struct Editor {
    /// The effect's id.
    pub effect: String,
    pub document: Document,
    /// The selected layer. The last one is on top.
    pub layer: usize,
    pub name: TextEdit,
    /// A picture of each layer alone.
    pub pictures: Vec<Pixels>,
    undo: Vec<Document>,
    last: Option<(String, Instant)>,
}

impl Editor {
    pub fn new(effect: &str, document: Document) -> Self {
        let mut editor = Editor {
            effect: effect.into(),
            layer: document.layers.len().saturating_sub(1),
            name: TextEdit::new(document.metadata.name.as_str()),
            pictures: Vec::new(),
            undo: Vec::new(),
            last: None,
            document,
        };
        editor.draw();
        editor
    }

    /// Changes the effect with `control`. Returns whether anything is different; what would not be
    /// a valid effect is left out.
    pub fn change(&mut self, control: &str, f: impl FnOnce(&mut Document)) -> bool {
        let mut next = self.document.clone();
        f(&mut next);
        let broken =
            |d: &Document| d.validate().iter().any(|issue| issue.severity == rexf::Severity::Error);
        if next == self.document || broken(&next) {
            return false;
        }
        // It is no longer the effect that id names.
        next.metadata.id = None;
        let now = Instant::now();
        let same = |(c, at): &(String, Instant)| c == control && now - *at < TOGETHER;
        if !self.last.as_ref().is_some_and(same) {
            self.undo.push(self.document.clone());
            if self.undo.len() > UNDO {
                self.undo.remove(0);
            }
        }
        self.last = Some((control.into(), now));
        self.document = next;
        self.draw();
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(before) = self.undo.pop() else { return false };
        self.document = before;
        self.last = None;
        self.name = TextEdit::new(self.document.metadata.name.as_str());
        self.draw();
        true
    }

    fn draw(&mut self) {
        self.layer = self.layer.min(self.document.layers.len().saturating_sub(1));
        let picture = |layer: &Layer| {
            let alone = Layer {
                opacity: Number::Constant(1.0),
                visible: Number::Constant(1.0),
                blend: Blend::Normal,
                ..layer.clone()
            };
            swatch(&Document { layers: vec![alone], ..self.document.clone() }, &Values::new())
        };
        self.pictures = self.document.layers.iter().map(picture).collect();
    }
}

/// A first effect to change into something else.
pub fn blank(name: &str) -> Document {
    let colors = ["#ff2d55", "#7a2bff", "#00c2ff"].map(|c| c.parse().expect("a color"));
    let mut layer = new_layer(Kind::Stripes, &colors);
    if let LayerKind::Gradient(gradient) = &mut layer.kind {
        gradient.phase = movement_of(1, 0.0, Wrap::Repeat);
    }
    Document {
        rexf: "1.0".into(),
        metadata: rexf::Metadata { name: name.into(), ..Default::default() },
        color_space: Default::default(),
        duration: 8.0,
        looping: Default::default(),
        parameters: Vec::new(),
        palettes: Default::default(),
        background: None,
        layers: vec![layer],
        extensions_used: Vec::new(),
        extensions_required: Vec::new(),
        extensions: Default::default(),
    }
}

/// `name`, or `name 2` and so on if there is one already.
pub fn free_name<'a>(name: &str, taken: impl Iterator<Item = &'a str>) -> String {
    let taken: Vec<String> = taken.map(str::to_lowercase).collect();
    let numbered = (2..).map(|n| format!("{name} {n}"));
    let mut names = std::iter::once(name.to_string()).chain(numbered);
    names.find(|n| !taken.contains(&n.to_lowercase())).expect("numbers do not end")
}

// Layers

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Solid,
    Stripes,
    Rings,
    Wheel,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Solid, Kind::Stripes, Kind::Rings, Kind::Wheel];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Solid => "One color",
            Kind::Stripes => "Stripes",
            Kind::Rings => "Rings",
            Kind::Wheel => "Wheel",
        }
    }

    pub fn of(layer: &Layer) -> Self {
        match &layer.kind {
            LayerKind::Solid { .. } => Kind::Solid,
            LayerKind::Gradient(g) => match g.shape {
                Shape::Linear => Kind::Stripes,
                Shape::Radial => Kind::Rings,
                Shape::Angular => Kind::Wheel,
            },
        }
    }

    fn shape(self) -> Shape {
        match self {
            Kind::Solid | Kind::Stripes => Shape::Linear,
            Kind::Rings => Shape::Radial,
            Kind::Wheel => Shape::Angular,
        }
    }
}

pub fn title(layer: &Layer) -> &str {
    layer.name.as_deref().unwrap_or(Kind::of(layer).label())
}

pub fn new_layer(kind: Kind, colors: &[Color]) -> Layer {
    let kind = if kind == Kind::Solid {
        let first = colors.first().copied().unwrap_or(Color::BLACK);
        LayerKind::Solid { color: ColorSource::Constant(first) }
    } else {
        LayerKind::Gradient(Gradient {
            shape: kind.shape(),
            palette: PaletteSource::Inline(Box::new(palette(
                colors.iter().copied().map(Stop::from).collect(),
            ))),
            angle: Number::Constant(0.0),
            frequency: Number::Constant(1.0),
            phase: Number::Constant(0.0),
            center: [Number::Constant(0.5), Number::Constant(0.5)],
        })
    };
    Layer {
        name: None,
        kind,
        opacity: Number::Constant(1.0),
        blend: Blend::Normal,
        visible: Number::Constant(1.0),
    }
}

fn palette(stops: Vec<Stop>) -> Palette {
    Palette {
        stops: Stops::List(stops),
        interpolation: Default::default(),
        easing: Easing::Linear,
        wrap: Wrap::Repeat,
    }
}

/// Gives a layer another shape. It keeps its colors.
pub fn set_kind(document: &mut Document, index: usize, kind: Kind) {
    let stops = stops(document, index).unwrap_or_else(|| vec![WHITE.into()]);
    let Some(layer) = document.layers.get_mut(index) else { return };
    if Kind::of(layer) == kind {
        return;
    }
    // A name such as "Rings" would no longer be true.
    layer.name = None;
    match &mut layer.kind {
        LayerKind::Gradient(gradient) if kind != Kind::Solid => gradient.shape = kind.shape(),
        _ => {
            let colors: Vec<Color> = stops.iter().map(|s| s.color).collect();
            layer.kind = new_layer(kind, &colors).kind;
        }
    }
}

// Colors

/// Where a layer's colors are kept.
enum Place {
    /// In the layer, a color or a palette.
    Layer,
    Named(String),
    Parameter(String),
}

fn find_palette<'a>(document: &'a Document, source: &'a PaletteSource) -> Option<&'a Palette> {
    match source {
        PaletteSource::Named(name) => document.palettes.get(name),
        PaletteSource::Inline(palette) => Some(palette),
    }
}

fn place(document: &Document, layer: &Layer) -> Option<Place> {
    let source = match &layer.kind {
        LayerKind::Gradient(gradient) => &gradient.palette,
        LayerKind::Solid { color } => match color {
            ColorSource::Constant(_) => return Some(Place::Layer),
            ColorSource::Parameter(id) => return Some(Place::Parameter(id.clone())),
            ColorSource::Palette(lookup) => &lookup.palette,
            ColorSource::Track(_) => return None,
        },
    };
    Some(match (&find_palette(document, source)?.stops, source) {
        (Stops::Parameter(id), _) => Place::Parameter(id.clone()),
        (_, PaletteSource::Named(name)) => Place::Named(name.clone()),
        _ => Place::Layer,
    })
}

/// The palette a layer uses, unless it is one color.
pub fn layer_palette<'a>(document: &'a Document, layer: &'a Layer) -> Option<&'a Palette> {
    match &layer.kind {
        LayerKind::Gradient(gradient) => find_palette(document, &gradient.palette),
        LayerKind::Solid { .. } => None,
    }
}

/// A layer's colors, or `None` if they change in a way that is not a list.
pub fn stops(document: &Document, index: usize) -> Option<Vec<Stop>> {
    let layer = document.layers.get(index)?;
    match place(document, layer)? {
        Place::Parameter(id) => match &document.parameters.iter().find(|p| p.id == id)?.kind {
            ParameterKind::Color { default } => Some(vec![(*default).into()]),
            ParameterKind::Palette { default, .. } => Some(default.clone()),
            _ => None,
        },
        Place::Named(name) => list(document.palettes.get(&name)?),
        Place::Layer => match &layer.kind {
            LayerKind::Solid { color: ColorSource::Constant(color) } => Some(vec![(*color).into()]),
            LayerKind::Solid { color: ColorSource::Palette(lookup) } => {
                list(find_palette(document, &lookup.palette)?)
            }
            LayerKind::Solid { .. } => None,
            LayerKind::Gradient(gradient) => list(find_palette(document, &gradient.palette)?),
        },
    }
}

fn list(palette: &Palette) -> Option<Vec<Stop>> {
    match &palette.stops {
        Stops::List(stops) => Some(stops.clone()),
        Stops::Parameter(_) => None,
    }
}

/// How many colors a layer takes, at least and at most.
pub fn stops_range(document: &Document, index: usize) -> (usize, usize) {
    let Some(layer) = document.layers.get(index) else { return (1, 1) };
    match place(document, layer) {
        Some(Place::Parameter(id)) => {
            match document.parameters.iter().find(|p| p.id == id).map(|p| &p.kind) {
                Some(ParameterKind::Palette { min_stops, max_stops, .. }) => {
                    (min_stops.unwrap_or(1), max_stops.unwrap_or(MOST_STOPS).min(MOST_STOPS))
                }
                _ => (1, 1),
            }
        }
        Some(Place::Layer)
            if matches!(layer.kind, LayerKind::Solid { color: ColorSource::Constant(_) }) =>
        {
            (1, 1)
        }
        _ => (1, MOST_STOPS),
    }
}

/// Gives a layer other colors, wherever it keeps them. Other layers may use the same ones.
pub fn set_stops(document: &mut Document, index: usize, stops: Vec<Stop>) {
    let Some(place) = document.layers.get(index).map(|layer| place(document, layer)) else {
        return;
    };
    let Some(first) = stops.first().map(|s| s.color) else { return };
    let layer = &mut document.layers[index];
    match place {
        Some(Place::Parameter(id)) => {
            match document.parameters.iter_mut().find(|p| p.id == id).map(|p| &mut p.kind) {
                Some(ParameterKind::Color { default }) => *default = first,
                Some(ParameterKind::Palette { default, .. }) => *default = stops,
                _ => {}
            }
        }
        Some(Place::Named(name)) => {
            if let Some(palette) = document.palettes.get_mut(&name) {
                palette.stops = Stops::List(stops);
            }
        }
        Some(Place::Layer) => match &mut layer.kind {
            LayerKind::Gradient(Gradient { palette: PaletteSource::Inline(palette), .. }) => {
                palette.stops = Stops::List(stops);
            }
            LayerKind::Solid { color: ColorSource::Palette(lookup) } => {
                if let PaletteSource::Inline(palette) = &mut lookup.palette {
                    palette.stops = Stops::List(stops);
                }
            }
            LayerKind::Solid { color } => *color = ColorSource::Constant(first),
            LayerKind::Gradient(_) => {}
        },
        // Colors that change over time give way.
        None => {
            if let LayerKind::Solid { color } = &mut layer.kind {
                *color = ColorSource::Constant(first);
            }
        }
    }
}

/// How many other layers change along with this one's colors.
pub fn sharing(document: &Document, index: usize) -> usize {
    let key = |layer: &Layer| match place(document, layer) {
        Some(Place::Parameter(id)) => Some((true, id)),
        Some(Place::Named(name)) => Some((false, name)),
        _ => None,
    };
    let Some(own) = document.layers.get(index).and_then(key) else { return 0 };
    document.layers.iter().filter(|l| key(l).as_ref() == Some(&own)).count() - 1
}

/// Changes how a layer's palette is read. A palette shared by name changes for all its layers.
pub fn change_palette(document: &mut Document, index: usize, f: impl FnOnce(&mut Palette)) {
    let Some(layer) = document.layers.get_mut(index) else { return };
    let LayerKind::Gradient(gradient) = &mut layer.kind else { return };
    match &mut gradient.palette {
        PaletteSource::Inline(palette) => f(palette),
        PaletteSource::Named(name) => {
            if let Some(palette) = document.palettes.get_mut(name) {
                f(palette);
            }
        }
    }
}

/// Changes what the colors do past their end. The layer goes on moving as fast.
pub fn set_wrap(document: &mut Document, index: usize, wrap: Wrap) {
    let layer = &document.layers[index];
    let Some(before) = layer_palette(document, layer).map(|p| p.wrap) else { return };
    let times = match &layer.kind {
        LayerKind::Gradient(gradient) => movement(&gradient.phase, before),
        LayerKind::Solid { .. } => None,
    };
    change_palette(document, index, |p| p.wrap = wrap);
    if let (Some(times), LayerKind::Gradient(gradient)) = (times, &mut document.layers[index].kind)
    {
        gradient.phase = movement_of(times, start(&gradient.phase), wrap);
    }
}

// Movement

/// Passes through the palette until it looks the same again.
fn period(wrap: Wrap) -> f64 {
    if wrap == Wrap::Mirror { 2.0 } else { 1.0 }
}

fn constant(number: &Number) -> Option<f64> {
    match number {
        Number::Constant(v) => Some(*v),
        _ => None,
    }
}

/// Times a phase goes through the palette in one loop, less than 0 for backwards. `None` if it
/// moves in another way.
pub fn movement(phase: &Number, wrap: Wrap) -> Option<i32> {
    let track = match phase {
        Number::Constant(_) => return Some(0),
        Number::Track(track) => track,
        Number::Parameter(_) => return None,
    };
    let [first, last] = &track.keyframes[..] else { return None };
    if (first.at, last.at) != (0.0, 1.0) || !first.easing.is_linear() {
        return None;
    }
    let passes = (constant(&last.value)? - constant(&first.value)?) / period(wrap);
    let times = passes * f64::from(track.repeat);
    (passes.fract() == 0.0 && passes != 0.0 && times.abs() <= 1000.0).then_some(times as i32)
}

/// Where a phase starts.
pub fn start(phase: &Number) -> f64 {
    match phase {
        Number::Constant(v) => Some(*v),
        Number::Track(track) => track.keyframes.first().and_then(|k| constant(&k.value)),
        Number::Parameter(_) => None,
    }
    .unwrap_or(0.0)
}

pub fn movement_of(times: i32, start: f64, wrap: Wrap) -> Number {
    if times == 0 {
        return Number::Constant(start);
    }
    let end = start + f64::from(times.signum()) * period(wrap);
    track(&[(0.0, start), (1.0, end)], Easing::Linear, times.unsigned_abs())
}

fn track(keys: &[(f64, f64)], easing: Easing, repeat: u32) -> Number {
    let key =
        |(at, value): &(f64, f64)| Keyframe { at: *at, value: Number::Constant(*value), easing };
    let keyframes = keys.iter().map(key).collect();
    Number::Track(Track { keyframes, repeat, interpolation: Default::default() })
}

/// How strong a layer is, and how often it comes and goes in one loop: 0 if it stays. `None` if it
/// changes in another way.
pub fn pulse(opacity: &Number) -> Option<(f64, u32)> {
    let track = match opacity {
        Number::Constant(v) => return Some((*v, 0)),
        Number::Track(track) => track,
        Number::Parameter(_) => return None,
    };
    let keys: Option<Vec<_>> =
        track.keyframes.iter().map(|k| Some((k.at, constant(&k.value)?))).collect();
    match keys?[..] {
        [(0.0, 0.0), (0.5, high), (1.0, 0.0)] => Some((high, track.repeat)),
        _ => None,
    }
}

pub fn pulse_of(strength: f64, times: u32) -> Number {
    match times {
        0 => Number::Constant(strength),
        _ => track(&[(0.0, 0.0), (0.5, strength), (1.0, 0.0)], Easing::Sine, times),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn built_in(name: &str) -> Document {
        let (library, _) = rgb_effects::Library::load(std::path::Path::new("does-not-exist"));
        library.find(name).unwrap().document.clone()
    }

    fn valid(document: &Document) -> bool {
        document.validate().iter().all(|i| i.severity != rexf::Severity::Error)
    }

    fn color(hex: &str) -> Color {
        hex.parse().unwrap()
    }

    #[test]
    fn looking_at_an_effect_does_not_change_it() {
        let (library, _) = rgb_effects::Library::load(std::path::Path::new("does-not-exist"));
        for effect in library.effects() {
            let mut document = effect.document.clone();
            for i in 0..document.layers.len() {
                if let Some(stops) = stops(&document, i) {
                    let (least, most) = stops_range(&document, i);
                    assert!((least..=most).contains(&stops.len()), "{} {i}", effect.id);
                    set_stops(&mut document, i, stops);
                }
                set_kind(&mut document, i, Kind::of(&effect.document.layers[i]));
                let layer = &mut document.layers[i];
                if let Some((strength, times)) = pulse(&layer.opacity) {
                    let again = pulse(&pulse_of(strength, times));
                    assert_eq!(again, Some((strength, times)));
                }
            }
            assert_eq!(document, effect.document);
        }
    }

    #[test]
    fn every_shape_can_become_every_other() {
        let mut document = blank("Mine");
        let colors = stops(&document, 0).unwrap();
        assert_eq!(colors.len(), 3);
        for kind in [Kind::Rings, Kind::Wheel, Kind::Stripes] {
            set_kind(&mut document, 0, kind);
            assert_eq!(Kind::of(&document.layers[0]), kind);
            assert_eq!(stops(&document, 0).unwrap(), colors);
            assert!(valid(&document));
        }
        set_kind(&mut document, 0, Kind::Solid);
        assert_eq!(stops(&document, 0).unwrap(), colors[..1]);
        assert_eq!(stops_range(&document, 0), (1, 1));
        set_kind(&mut document, 0, Kind::Rings);
        assert!(valid(&document));
    }

    #[test]
    fn movement_keeps_its_speed_and_never_jumps() {
        let mut document = blank("Mine");
        for wrap in [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp] {
            for times in [-3, 0, 4] {
                assert_eq!(movement(&movement_of(times, 0.25, wrap), wrap), Some(times));
            }
        }
        let phase = |d: &Document| match &d.layers[0].kind {
            LayerKind::Gradient(g) => g.phase.clone(),
            LayerKind::Solid { .. } => panic!(),
        };
        set_wrap(&mut document, 0, Wrap::Mirror);
        assert_eq!(movement(&phase(&document), Wrap::Mirror), Some(1));
        let mut sampler = rexf::Sampler::new(&document, &Values::new()).unwrap();
        let mut at = |t: f64| {
            sampler.set_time(t);
            sampler.rgb8(0.3, 0.5)
        };
        let (first, last) = (at(0.0), at(document.duration - 1e-6));
        assert!((0..3).all(|c| first[c].abs_diff(last[c]) <= 2), "{first:?} {last:?}");
    }

    #[test]
    fn colors_are_changed_where_they_are_kept() {
        // Several of its layers use the same setting.
        let mut music = built_in("Music");
        let shared = (0..music.layers.len()).find(|i| sharing(&music, *i) > 0).unwrap();
        set_stops(&mut music, shared, vec![color("#00ff00").into()]);
        let own = music.parameters.iter().find(|p| p.id == "colors").unwrap();
        assert_eq!(own.default_value(), rexf::Value::Stops(vec![color("#00ff00").into()]));
        assert!(valid(&music));
    }

    #[test]
    fn a_drag_is_undone_in_one_step() {
        let mut editor = Editor::new("user.mine", blank("Mine"));
        let before = editor.document.clone();
        for v in 1..=5 {
            assert!(editor.change("length", |d| d.duration = f64::from(v)));
        }
        assert!(editor.change("add", |d| d.layers.push(new_layer(Kind::Solid, &[WHITE]))));
        assert_eq!(editor.pictures.len(), 2);
        assert!(!editor.change("length", |d| d.duration = -1.0), "not an effect");
        assert!(!editor.change("add", |d| d.duration = 5.0), "already so");
        assert!(editor.undo());
        assert_eq!((editor.document.duration, editor.pictures.len()), (5.0, 1));
        assert!(editor.undo() && editor.document == before);
        assert!(!editor.undo() && !editor.can_undo());
    }

    #[test]
    fn names_are_not_used_twice() {
        let taken = ["My effect", "my effect 2", "Ember"];
        assert_eq!(free_name("My effect", taken.into_iter()), "My effect 3");
        assert_eq!(free_name("Ember copy", taken.into_iter()), "Ember copy");
    }
}
