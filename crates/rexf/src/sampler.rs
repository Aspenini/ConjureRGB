//! Turning a document into colours at a time and place (§8–§10).

use crate::validate::stops_problem;
use crate::*;
use std::f64::consts::TAU;

/// A document compiled for playback with a fixed set of parameter values.
///
/// Compiling allocates; [`set_time`](Self::set_time) and [`color`](Self::color) do not.
#[derive(Debug, Clone)]
pub struct Sampler {
    duration: f64,
    looping: Loop,
    background: Track1<Color>,
    layers: Vec<CompiledLayer>,
    animated: bool,
    now_background: Color,
    now: Vec<LayerNow>,
}

/// A colour or number source with parameters resolved.
#[derive(Debug, Clone)]
enum Track1<T> {
    Constant(T),
    Lookup(CompiledPalette, Box<Track1<f64>>),
    Keys { keys: Vec<(f64, T, Easing)>, repeat: f64, space: InterpolationSpace },
}

#[derive(Debug, Clone)]
struct CompiledPalette {
    /// Position and colour, already converted to `space`.
    stops: Vec<(f64, Color)>,
    space: InterpolationSpace,
    easing: Easing,
    wrap: Wrap,
}

#[derive(Debug, Clone)]
struct CompiledLayer {
    opacity: Track1<f64>,
    blend: Blend,
    fill: Fill,
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)] // A document has a handful of layers.
enum Fill {
    Solid(Track1<Color>),
    Gradient {
        shape: Shape,
        palette: CompiledPalette,
        angle: Track1<f64>,
        frequency: Track1<f64>,
        phase: Track1<f64>,
        center: [Track1<f64>; 2],
    },
}

/// A layer's properties at the current time.
#[derive(Debug, Clone, Copy)]
struct LayerNow {
    opacity: f64,
    color: Color,
    direction: [f64; 2],
    frequency: f64,
    phase: f64,
    center: [f64; 2],
}

/// Values that can be mixed between two keyframes.
trait Mix: Copy {
    fn mix(self, to: Self, k: f64, space: InterpolationSpace) -> Self;
}

impl Mix for f64 {
    fn mix(self, to: f64, k: f64, _: InterpolationSpace) -> f64 {
        self + (to - self) * k
    }
}

impl Mix for Color {
    fn mix(self, to: Color, k: f64, space: InterpolationSpace) -> Color {
        space.decode(space.encode(self).lerp(space.encode(to), k))
    }
}

impl<T: Mix> Track1<T> {
    fn is_animated(&self) -> bool {
        match self {
            Track1::Constant(_) => false,
            Track1::Lookup(_, at) => at.is_animated(),
            Track1::Keys { keys, .. } => keys.len() > 1,
        }
    }

    fn sample_keys(keys: &[(f64, T, Easing)], repeat: f64, space: InterpolationSpace, u: f64) -> T {
        // §8.1: the end of the pass is the end of the last repetition, not the start of another.
        let u = if u >= 1.0 { 1.0 } else { (u * repeat).fract() };
        let after = keys.partition_point(|k| k.0 <= u);
        if after == 0 {
            return keys[0].1;
        }
        let (at, value, easing) = keys[after - 1];
        let Some(&(next_at, next, _)) = keys.get(after) else { return value };
        value.mix(next, easing.apply((u - at) / (next_at - at)), space)
    }
}

impl Track1<f64> {
    fn at(&self, u: f64) -> f64 {
        match self {
            Track1::Constant(v) => *v,
            Track1::Keys { keys, repeat, space } => Self::sample_keys(keys, *repeat, *space, u),
            Track1::Lookup(..) => 0.0,
        }
    }
}

impl Track1<Color> {
    fn at(&self, u: f64) -> Color {
        match self {
            Track1::Constant(v) => *v,
            Track1::Lookup(palette, at) => palette.at(at.at(u)),
            Track1::Keys { keys, repeat, space } => Self::sample_keys(keys, *repeat, *space, u),
        }
    }
}

impl CompiledPalette {
    /// Reads the palette at any real position (§7.2).
    fn at(&self, s: f64) -> Color {
        let stops = &self.stops;
        let (first, last) = (stops[0], stops[stops.len() - 1]);
        let s = match self.wrap {
            Wrap::Repeat => s.rem_euclid(1.0),
            Wrap::Mirror => {
                let m = s.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
            Wrap::Clamp => s.clamp(0.0, 1.0),
        };
        let after = stops.partition_point(|k| k.0 <= s);
        let (a, b, s) = if after > 0 && after < stops.len() {
            (stops[after - 1], stops[after], s)
        } else if self.wrap != Wrap::Repeat {
            return self.space.decode(if after == 0 { first.1 } else { last.1 });
        } else {
            // The segment that joins the last colour to the first, across the seam.
            let s = if after == 0 { s + 1.0 } else { s };
            (last, (first.0 + 1.0, first.1), s)
        };
        let span = b.0 - a.0;
        let p = if span > 0.0 { (s - a.0) / span } else { 0.0 };
        self.space.decode(a.1.lerp(b.1, self.easing.apply(p)))
    }
}

struct Compiler<'a> {
    doc: &'a Document,
    values: &'a Values,
}

impl Compiler<'_> {
    fn parameter(&self, id: &str) -> Option<(&ParameterKind, Option<&Value>)> {
        self.doc.parameters.iter().find(|p| p.id == id).map(|p| (&p.kind, self.values.get(id)))
    }

    // Values of the wrong type fall back to the default (§6.2), so a stale setting never breaks
    // playback.

    fn number_parameter(&self, id: &str) -> f64 {
        match self.parameter(id) {
            Some((ParameterKind::Number { min, max, default, .. }, v)) => match v {
                Some(Value::Number(n)) if n.is_finite() => n.clamp(*min, *max),
                _ => *default,
            },
            Some((ParameterKind::Boolean { default }, v)) => match v {
                Some(Value::Boolean(b)) => f64::from(u8::from(*b)),
                _ => f64::from(u8::from(*default)),
            },
            Some((ParameterKind::Choice { options, default }, v)) => {
                let find = |id: &str| options.iter().find(|o| o.id == id).map(|o| o.value);
                match v {
                    Some(Value::Text(id)) => find(id),
                    _ => None,
                }
                .or_else(|| find(default))
                .unwrap_or(0.0)
            }
            _ => 0.0,
        }
    }

    fn color_parameter(&self, id: &str) -> Color {
        match self.parameter(id) {
            Some((ParameterKind::Color { default }, v)) => match v {
                Some(Value::Text(hex)) => hex.parse().unwrap_or(*default),
                _ => *default,
            },
            _ => Color::BLACK,
        }
    }

    fn number(&self, n: &Number) -> Track1<f64> {
        match n {
            Number::Constant(v) => Track1::Constant(*v),
            Number::Parameter(p) => {
                Track1::Constant(self.number_parameter(&p.param) * p.scale + p.offset)
            }
            Number::Track(t) => Track1::Keys {
                keys: t
                    .keyframes
                    .iter()
                    .map(|k| (k.at, self.number(&k.value).at(0.0), k.easing))
                    .collect(),
                repeat: f64::from(t.repeat),
                space: InterpolationSpace::Srgb,
            },
        }
    }

    fn color(&self, c: &ColorSource) -> Track1<Color> {
        match c {
            ColorSource::Constant(c) => Track1::Constant(*c),
            ColorSource::Parameter(id) => Track1::Constant(self.color_parameter(id)),
            ColorSource::Palette(p) => {
                Track1::Lookup(self.palette_source(&p.palette), Box::new(self.number(&p.at)))
            }
            ColorSource::Track(t) => Track1::Keys {
                keys: t
                    .keyframes
                    .iter()
                    .map(|k| (k.at, self.color(&k.value).at(0.0), k.easing))
                    .collect(),
                repeat: f64::from(t.repeat),
                space: t.interpolation,
            },
        }
    }

    fn palette_source(&self, p: &PaletteSource) -> CompiledPalette {
        match p {
            PaletteSource::Named(name) => self.palette(&self.doc.palettes[name]),
            PaletteSource::Inline(p) => self.palette(p),
        }
    }

    fn palette(&self, p: &Palette) -> CompiledPalette {
        let stops: &[Stop] = match &p.stops {
            Stops::List(list) => list,
            Stops::Parameter(id) => match self.parameter(id) {
                Some((ParameterKind::Palette { default, min_stops, max_stops }, v)) => match v {
                    Some(Value::Stops(s))
                        if stops_problem(s).is_none()
                            && s.len() >= min_stops.unwrap_or(1)
                            && s.len() <= max_stops.unwrap_or(usize::MAX) =>
                    {
                        s
                    }
                    _ => default,
                },
                _ => &[],
            },
        };
        // §7.1: unpinned colours are evenly spaced. A cyclic palette leaves room for the blend
        // from the last colour back to the first.
        let gaps = match p.wrap {
            Wrap::Repeat => stops.len(),
            _ => (stops.len() - 1).max(1),
        };
        CompiledPalette {
            stops: stops
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    (s.at.unwrap_or(i as f64 / gaps as f64), p.interpolation.encode(s.color))
                })
                .collect(),
            space: p.interpolation,
            easing: p.easing,
            wrap: p.wrap,
        }
    }
}

impl Sampler {
    /// Compiles `doc` with `values`, or returns the document's errors.
    pub fn new(doc: &Document, values: &Values) -> Result<Self, Error> {
        let errors: Vec<_> =
            doc.validate().into_iter().filter(|i| i.severity == Severity::Error).collect();
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let c = Compiler { doc, values };
        let background =
            doc.background.as_ref().map_or(Track1::Constant(Color::BLACK), |b| c.color(b));
        let mut layers = Vec::with_capacity(doc.layers.len());
        for layer in &doc.layers {
            if c.number(&layer.visible).at(0.0) < 0.5 {
                continue;
            }
            let opacity = c.number(&layer.opacity);
            let fill = match &layer.kind {
                LayerKind::Solid { color } => Fill::Solid(c.color(color)),
                LayerKind::Gradient(g) => Fill::Gradient {
                    shape: g.shape,
                    palette: c.palette_source(&g.palette),
                    angle: c.number(&g.angle),
                    frequency: c.number(&g.frequency),
                    phase: c.number(&g.phase),
                    center: [c.number(&g.center[0]), c.number(&g.center[1])],
                },
            };
            layers.push(CompiledLayer { opacity, blend: layer.blend, fill });
        }
        let animated = background.is_animated()
            || layers.iter().any(|l| {
                l.opacity.is_animated()
                    || match &l.fill {
                        Fill::Solid(c) => c.is_animated(),
                        Fill::Gradient { angle, frequency, phase, center, .. } => {
                            [angle, frequency, phase, &center[0], &center[1]]
                                .iter()
                                .any(|t| t.is_animated())
                        }
                    }
            });
        let mut sampler = Sampler {
            duration: doc.duration,
            looping: doc.looping,
            background,
            now: Vec::with_capacity(layers.len()),
            layers,
            animated,
            now_background: Color::BLACK,
        };
        sampler.set_time(0.0);
        Ok(sampler)
    }

    /// Whether the output ever changes with time.
    pub fn is_animated(&self) -> bool {
        self.animated
    }

    /// Whether nothing changes any more at or after `t` seconds.
    pub fn is_finished(&self, t: f64) -> bool {
        !self.animated
            || match self.looping {
                Loop { mode: LoopMode::Once, .. } => t >= self.duration,
                Loop { count: Some(n), .. } => t >= self.duration * f64::from(n),
                _ => false,
            }
    }

    /// Position within the pass at `t` seconds, `0..=1` (§8.1).
    pub fn progress(&self, t: f64) -> f64 {
        let v = if t.is_finite() { (t / self.duration).max(0.0) } else { 0.0 };
        let Loop { mode, count } = self.looping;
        if mode == LoopMode::Once {
            return v.min(1.0);
        }
        let count = count.map(f64::from);
        match (mode, count) {
            (LoopMode::PingPong, Some(n)) if v >= n => n.rem_euclid(2.0),
            (LoopMode::PingPong, _) => {
                let m = v.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
            (_, Some(n)) if v >= n => 1.0,
            _ => v.fract(),
        }
    }

    /// Moves to `t` seconds after the start. Every later sample is for this instant.
    pub fn set_time(&mut self, t: f64) {
        let u = self.progress(t);
        self.now_background = self.background.at(u);
        self.now.clear();
        self.now.extend(self.layers.iter().map(|layer| {
            let mut now = LayerNow {
                opacity: layer.opacity.at(u).clamp(0.0, 1.0),
                color: Color::BLACK,
                direction: [1.0, 0.0],
                frequency: 1.0,
                phase: 0.0,
                center: [0.5, 0.5],
            };
            match &layer.fill {
                Fill::Solid(color) => now.color = color.at(u),
                Fill::Gradient { angle, frequency, phase, center, .. } => {
                    let (sin, cos) = angle.at(u).to_radians().sin_cos();
                    now.direction = [cos, sin];
                    now.frequency = frequency.at(u);
                    now.phase = phase.at(u);
                    now.center = [center[0].at(u), center[1].at(u)];
                }
            }
            now
        }));
    }

    /// The colour at canvas position `x`, `y` (both nominally `0..=1`). Always opaque.
    pub fn color(&self, x: f64, y: f64) -> Color {
        let mut out = over(Color::BLACK, self.now_background, 1.0, Blend::Normal);
        for (layer, now) in self.layers.iter().zip(&self.now) {
            if now.opacity <= 0.0 {
                continue;
            }
            let source = match &layer.fill {
                Fill::Solid(_) => now.color,
                Fill::Gradient { shape, palette, .. } => {
                    let (dx, dy) = (x - now.center[0], y - now.center[1]);
                    let d = match shape {
                        // The centre is half-way along, so 0..1 spans the canvas at 0 degrees.
                        Shape::Linear => dx * now.direction[0] + dy * now.direction[1] + 0.5,
                        Shape::Radial => 2.0 * dx.hypot(dy),
                        Shape::Angular => {
                            let a = dy.atan2(dx) - now.direction[1].atan2(now.direction[0]);
                            (a / TAU).rem_euclid(1.0)
                        }
                    };
                    palette.at(d * now.frequency - now.phase)
                }
            };
            out = over(out, source, now.opacity, layer.blend);
        }
        out
    }

    /// [`color`](Self::color) as 8-bit sRGB.
    pub fn rgb8(&self, x: f64, y: f64) -> [u8; 3] {
        self.color(x, y).to_rgb8()
    }
}

/// Composites `source` onto the opaque `backdrop` (§9.2).
fn over(backdrop: Color, source: Color, opacity: f64, blend: Blend) -> Color {
    let a = (source.a * opacity).clamp(0.0, 1.0);
    let mix = |b: f64, s: f64| {
        let blended = match blend {
            Blend::Normal => s,
            Blend::Add => b + s,
            Blend::Multiply => b * s,
            Blend::Screen => 1.0 - (1.0 - b) * (1.0 - s),
        };
        (b * (1.0 - a) + blended.min(1.0) * a).clamp(0.0, 1.0)
    };
    Color::rgb(mix(backdrop.r, source.r), mix(backdrop.g, source.g), mix(backdrop.b, source.b))
}
