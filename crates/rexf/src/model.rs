//! The document model (§4–§9), one type per object in the specification.

use crate::{Color, Easing, InterpolationSpace};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// Values chosen for an effect's parameters, by parameter id. Missing ids use the default.
pub type Values = BTreeMap<String, Value>;

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn is_num(v: &Number, n: f64) -> bool {
    matches!(v, Number::Constant(c) if *c == n)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    /// Specification version, `major.minor`.
    pub rexf: String,
    pub metadata: Metadata,
    /// The space of every colour in the file and of the output. Always sRGB in version 1.
    #[serde(default, skip_serializing_if = "is_default")]
    pub color_space: ColorSpace,
    /// Length of one pass, in seconds.
    pub duration: f64,
    #[serde(default, rename = "loop", skip_serializing_if = "is_default")]
    pub looping: Loop,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<Parameter>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub palettes: BTreeMap<String, Palette>,
    /// What the first layer is composited onto. Black when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<ColorSource>,
    pub layers: Vec<Layer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions_used: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions_required: Vec<String>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extensions: serde_json::Map<String, Json>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    pub name: String,
    /// Stable identifier, reverse-DNS style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<Author>,
    /// SPDX licence expression for the effect itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Revision of the effect, chosen by its author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ColorSpace {
    #[default]
    Srgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Loop {
    #[serde(default)]
    pub mode: LoopMode,
    /// Number of passes; absent means forever. Ignored by `once`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoopMode {
    #[default]
    Repeat,
    PingPong,
    Once,
}

/// One adjustable setting the author exposes (§6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub kind: ParameterKind,
}

impl Parameter {
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.id)
    }

    pub fn default_value(&self) -> Value {
        match &self.kind {
            ParameterKind::Number { default, .. } => Value::Number(*default),
            ParameterKind::Boolean { default } => Value::Boolean(*default),
            ParameterKind::Choice { default, .. } => Value::Text(default.clone()),
            ParameterKind::Color { default } => Value::Text(default.to_string()),
            ParameterKind::Palette { default, .. } => Value::Stops(default.clone()),
        }
    }

    /// Whether `value` would be used exactly as given. A [`crate::Sampler`] never fails on a
    /// value that is not: it clamps numbers and replaces the rest with the default (§6.2).
    pub fn accepts(&self, value: &Value) -> bool {
        match (&self.kind, value) {
            (ParameterKind::Number { min, max, .. }, Value::Number(n)) => (*min..=*max).contains(n),
            (ParameterKind::Boolean { .. }, Value::Boolean(_)) => true,
            (ParameterKind::Choice { options, .. }, Value::Text(t)) => {
                options.iter().any(|o| o.id == *t)
            }
            (ParameterKind::Color { .. }, Value::Text(t)) => t.parse::<Color>().is_ok(),
            (ParameterKind::Palette { min_stops, max_stops, .. }, Value::Stops(s)) => {
                (min_stops.unwrap_or(1)..=max_stops.unwrap_or(usize::MAX)).contains(&s.len())
                    && crate::validate::stops_problem(s).is_none()
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ParameterKind {
    Number {
        min: f64,
        max: f64,
        default: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
    Boolean {
        default: bool,
    },
    /// A named pick that stands for a number.
    Choice {
        options: Vec<ChoiceOption>,
        default: String,
    },
    Color {
        default: Color,
    },
    Palette {
        default: Vec<Stop>,
        #[serde(default, rename = "minStops", skip_serializing_if = "Option::is_none")]
        min_stops: Option<usize>,
        #[serde(default, rename = "maxStops", skip_serializing_if = "Option::is_none")]
        max_stops: Option<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub value: f64,
}

/// A value supplied for a parameter by the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Boolean(bool),
    Number(f64),
    /// A colour (`#rrggbb`) or the id of a choice.
    Text(String),
    Stops(Vec<Stop>),
}

/// A palette entry: a colour, optionally pinned to a position in `0..=1` (§7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub color: Color,
    pub at: Option<f64>,
}

impl From<Color> for Stop {
    fn from(color: Color) -> Self {
        Stop { color, at: None }
    }
}

#[derive(Serialize, Deserialize)]
struct PinnedStop {
    color: Color,
    at: f64,
}

impl Serialize for Stop {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.at {
            None => self.color.serialize(s),
            Some(at) => PinnedStop { color: self.color, at }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Stop {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Json::deserialize(d)? {
            v @ Json::Object(_) => {
                let p: PinnedStop = serde_json::from_value(v).map_err(D::Error::custom)?;
                Ok(Stop { color: p.color, at: Some(p.at) })
            }
            v => Ok(Stop { color: serde_json::from_value(v).map_err(D::Error::custom)?, at: None }),
        }
    }
}

/// Colours plus how to read between them (§7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub stops: Stops,
    #[serde(default, skip_serializing_if = "is_default")]
    pub interpolation: InterpolationSpace,
    #[serde(default, skip_serializing_if = "Easing::is_linear")]
    pub easing: Easing,
    #[serde(default, skip_serializing_if = "is_default")]
    pub wrap: Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wrap {
    /// Cyclic: the last colour blends back into the first.
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stops {
    List(Vec<Stop>),
    Parameter(String),
}

/// A palette given in place or by its name in the document's `palettes`.
#[derive(Debug, Clone, PartialEq)]
pub enum PaletteSource {
    Named(String),
    Inline(Box<Palette>),
}

/// A number: constant, parameter-driven or keyframed (§8).
#[derive(Debug, Clone, PartialEq)]
pub enum Number {
    Constant(f64),
    Parameter(NumberParameter),
    Track(Track<Number>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NumberParameter {
    pub param: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub offset: f64,
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

/// A colour: constant, parameter-driven, looked up in a palette or keyframed (§8).
#[derive(Debug, Clone, PartialEq)]
pub enum ColorSource {
    Constant(Color),
    Parameter(String),
    Palette(PaletteLookup),
    Track(Track<ColorSource>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteLookup {
    pub palette: PaletteSource,
    pub at: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: serde::de::DeserializeOwned"))]
pub struct Track<T> {
    pub keyframes: Vec<Keyframe<T>>,
    /// Whole passes through the keyframes per pass of the effect.
    #[serde(default = "one_u32", skip_serializing_if = "is_one_u32")]
    pub repeat: u32,
    /// Colour tracks only: the space neighbouring keyframes are mixed in.
    #[serde(default, skip_serializing_if = "is_default")]
    pub interpolation: InterpolationSpace,
}

fn one_u32() -> u32 {
    1
}

fn is_one_u32(v: &u32) -> bool {
    *v == 1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: serde::de::DeserializeOwned"))]
pub struct Keyframe<T> {
    /// Position within the pass, `0..=1`.
    pub at: f64,
    pub value: T,
    /// Shapes the segment that starts at this keyframe.
    #[serde(default, skip_serializing_if = "Easing::is_linear")]
    pub easing: Easing,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub kind: LayerKind,
    #[serde(default = "Number::one", skip_serializing_if = "Number::is_one")]
    pub opacity: Number,
    #[serde(default, skip_serializing_if = "is_default")]
    pub blend: Blend,
    /// The layer is skipped when this is below 0.5. Not keyframable; animate `opacity` instead.
    #[serde(default = "Number::one", skip_serializing_if = "Number::is_one")]
    pub visible: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum LayerKind {
    /// The same colour everywhere.
    Solid { color: ColorSource },
    /// A palette laid out in space.
    Gradient(Gradient),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gradient {
    #[serde(default, skip_serializing_if = "is_default")]
    pub shape: Shape,
    pub palette: PaletteSource,
    /// Degrees; 0 points right and 90 points down.
    #[serde(default, skip_serializing_if = "Number::is_zero")]
    pub angle: Number,
    /// Palette lengths across the canvas.
    #[serde(default = "Number::one", skip_serializing_if = "Number::is_one")]
    pub frequency: Number,
    /// Palette lengths to shift by.
    #[serde(default, skip_serializing_if = "Number::is_zero")]
    pub phase: Number,
    #[serde(default = "Gradient::center", skip_serializing_if = "Gradient::is_centered")]
    pub center: [Number; 2],
}

impl Gradient {
    fn center() -> [Number; 2] {
        [Number::Constant(0.5), Number::Constant(0.5)]
    }

    fn is_centered(c: &[Number; 2]) -> bool {
        is_num(&c[0], 0.5) && is_num(&c[1], 0.5)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shape {
    #[default]
    Linear,
    Radial,
    Angular,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Blend {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
}

impl Default for Number {
    fn default() -> Self {
        Number::Constant(0.0)
    }
}

impl Number {
    fn one() -> Self {
        Number::Constant(1.0)
    }

    fn is_one(&self) -> bool {
        is_num(self, 1.0)
    }

    fn is_zero(&self) -> bool {
        is_num(self, 0.0)
    }
}

// The four "one of several shapes" types pick a variant from the members present, so that a
// mistake inside one shape is reported as itself and not as "matched no variant".

impl Serialize for Number {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Number::Constant(v) => s.serialize_f64(*v),
            Number::Parameter(p) => p.serialize(s),
            Number::Track(t) => t.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Number {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Json::deserialize(d)?;
        if let Some(n) = v.as_f64() {
            return Ok(Number::Constant(n));
        }
        if let Some(b) = v.as_bool() {
            return Ok(Number::Constant(f64::from(u8::from(b))));
        }
        if v.get("param").is_some() {
            return serde_json::from_value(v).map(Number::Parameter).map_err(D::Error::custom);
        }
        if v.get("keyframes").is_some() {
            return serde_json::from_value(v).map(Number::Track).map_err(D::Error::custom);
        }
        Err(D::Error::custom("expected a number, { \"param\": … } or { \"keyframes\": … }"))
    }
}

#[derive(Serialize, Deserialize)]
struct ParamRef {
    param: String,
}

impl Serialize for ColorSource {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            ColorSource::Constant(c) => c.serialize(s),
            ColorSource::Parameter(p) => ParamRef { param: p.clone() }.serialize(s),
            ColorSource::Palette(p) => p.serialize(s),
            ColorSource::Track(t) => t.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for ColorSource {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Json::deserialize(d)?;
        let err = |e: serde_json::Error| D::Error::custom(e);
        if v.is_string() {
            serde_json::from_value(v).map(ColorSource::Constant).map_err(err)
        } else if v.get("param").is_some() {
            serde_json::from_value(v)
                .map(|p: ParamRef| ColorSource::Parameter(p.param))
                .map_err(err)
        } else if v.get("palette").is_some() {
            serde_json::from_value(v).map(ColorSource::Palette).map_err(err)
        } else if v.get("keyframes").is_some() {
            serde_json::from_value(v).map(ColorSource::Track).map_err(err)
        } else {
            Err(D::Error::custom(
                "expected a colour, { \"param\": … }, { \"palette\": …, \"at\": … } or { \"keyframes\": … }",
            ))
        }
    }
}

impl Serialize for Stops {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Stops::List(l) => l.serialize(s),
            Stops::Parameter(p) => ParamRef { param: p.clone() }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Stops {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Json::deserialize(d)?;
        if v.is_array() {
            serde_json::from_value(v).map(Stops::List).map_err(D::Error::custom)
        } else {
            serde_json::from_value(v)
                .map(|p: ParamRef| Stops::Parameter(p.param))
                .map_err(|_| D::Error::custom("expected a list of colours or { \"param\": … }"))
        }
    }
}

impl Serialize for PaletteSource {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            PaletteSource::Named(n) => s.serialize_str(n),
            PaletteSource::Inline(p) => p.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for PaletteSource {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Json::deserialize(d)? {
            Json::String(n) => Ok(PaletteSource::Named(n)),
            v => serde_json::from_value(v)
                .map(|p| PaletteSource::Inline(Box::new(p)))
                .map_err(D::Error::custom),
        }
    }
}
