//! Colours, their text form (§5) and the spaces they are interpolated in (§8.3).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A straight-alpha, gamma-encoded sRGB colour with components in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseColorError(String);

impl std::fmt::Display for ParseColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "`{}` is not a colour; write #RRGGBB or #RRGGBBAA", self.0)
    }
}

impl std::error::Error for ParseColorError {}

impl Color {
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);

    pub const fn rgb(r: f64, g: f64, b: f64) -> Self {
        Color { r, g, b, a: 1.0 }
    }

    pub fn from_rgb8([r, g, b]: [u8; 3]) -> Self {
        Color::rgb(f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0)
    }

    /// The colour as 8-bit sRGB, ignoring alpha. Rounds half up (§10).
    pub fn to_rgb8(self) -> [u8; 3] {
        [quantize(self.r), quantize(self.g), quantize(self.b)]
    }

    pub(crate) fn lerp(self, to: Color, k: f64) -> Color {
        let mix = |a: f64, b: f64| a + (b - a) * k;
        Color {
            r: mix(self.r, to.r),
            g: mix(self.g, to.g),
            b: mix(self.b, to.b),
            a: mix(self.a, to.a),
        }
    }
}

/// `floor(v * 255 + 0.5)` after clamping to `0..=1` (§10).
pub(crate) fn quantize(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5).floor() as u8
}

impl std::str::FromStr for Color {
    type Err = ParseColorError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseColorError(s.to_owned());
        let hex = s.strip_prefix('#').ok_or_else(err)?;
        if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err());
        }
        let byte = |i: usize| {
            u8::from_str_radix(&hex[i..i + 2], 16).map(|v| f64::from(v) / 255.0).map_err(|_| err())
        };
        let a = if hex.len() == 8 { byte(6)? } else { 1.0 };
        Ok(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a })
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [r, g, b] = self.to_rgb8();
        write!(f, "#{r:02x}{g:02x}{b:02x}")?;
        match quantize(self.a) {
            255 => Ok(()),
            a => write!(f, "{a:02x}"),
        }
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

/// The space in which two neighbouring colours are mixed (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InterpolationSpace {
    /// Gamma-encoded sRGB components.
    #[default]
    Srgb,
    /// Linear-light sRGB components.
    LinearSrgb,
    /// Björn Ottosson's Oklab.
    Oklab,
}

impl InterpolationSpace {
    /// A colour in this space, its components in `r`, `g` and `b`.
    pub fn encode(self, c: Color) -> Color {
        match self {
            InterpolationSpace::Srgb => c,
            InterpolationSpace::LinearSrgb => {
                Color { r: to_linear(c.r), g: to_linear(c.g), b: to_linear(c.b), a: c.a }
            }
            InterpolationSpace::Oklab => {
                let (r, g, b) = (to_linear(c.r), to_linear(c.g), to_linear(c.b));
                let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
                let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
                let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
                Color {
                    r: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
                    g: 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
                    b: 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
                    a: c.a,
                }
            }
        }
    }

    /// The sRGB colour of one in this space, as near as sRGB comes to it.
    pub fn decode(self, c: Color) -> Color {
        let clamp = |v: f64| v.clamp(0.0, 1.0);
        match self {
            InterpolationSpace::Srgb => c,
            InterpolationSpace::LinearSrgb => Color {
                r: from_linear(clamp(c.r)),
                g: from_linear(clamp(c.g)),
                b: from_linear(clamp(c.b)),
                a: c.a,
            },
            InterpolationSpace::Oklab => {
                let l = (c.r + 0.3963377774 * c.g + 0.2158037573 * c.b).powi(3);
                let m = (c.r - 0.1055613458 * c.g - 0.0638541728 * c.b).powi(3);
                let s = (c.r - 0.0894841775 * c.g - 1.2914855480 * c.b).powi(3);
                Color {
                    r: from_linear(clamp(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s)),
                    g: from_linear(clamp(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s)),
                    b: from_linear(clamp(-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s)),
                    a: c.a,
                }
            }
        }
    }
}

fn to_linear(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(v: f64) -> f64 {
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        for s in ["#000000", "#ff8800", "#12345678"] {
            assert_eq!(s.parse::<Color>().unwrap().to_string(), s);
        }
        for s in ["", "ff0000", "#fff", "#gg0000", "#ff00000", "#é0000"] {
            assert!(s.parse::<Color>().is_err(), "{s}");
        }
    }

    #[test]
    fn spaces_round_trip() {
        for space in [InterpolationSpace::LinearSrgb, InterpolationSpace::Oklab] {
            for rgb in [[0, 0, 0], [255, 255, 255], [255, 0, 0], [12, 200, 77], [1, 2, 3]] {
                assert_eq!(space.decode(space.encode(Color::from_rgb8(rgb))).to_rgb8(), rgb);
            }
        }
    }

    #[test]
    fn halves_round_up() {
        assert_eq!(quantize(0.5 / 255.0), 1);
        assert_eq!(quantize(0.49 / 255.0), 0);
        assert_eq!(quantize(2.0), 255);
    }
}
