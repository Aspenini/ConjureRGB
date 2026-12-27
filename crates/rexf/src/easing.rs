//! Easing functions (§8.2). Each maps progress `0..=1` to progress `0..=1`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Easing {
    #[default]
    Linear,
    /// Stay at the start value until the end of the segment.
    Hold,
    EaseIn,
    EaseOut,
    EaseInOut,
    Sine,
    /// Approach the end value exponentially: `(1 - e^(-rate*p)) / (1 - e^(-rate))`.
    Exponential {
        rate: f64,
    },
    /// `count` equal jumps, the first at `1/count`.
    Steps {
        count: u32,
    },
    /// CSS-style timing curve from (0,0) to (1,1).
    CubicBezier {
        points: [f64; 4],
    },
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Parametric {
    Exponential { rate: f64 },
    Steps { count: u32 },
    CubicBezier { points: [f64; 4] },
}

const NAMED: [(&str, Easing); 6] = [
    ("linear", Easing::Linear),
    ("hold", Easing::Hold),
    ("ease-in", Easing::EaseIn),
    ("ease-out", Easing::EaseOut),
    ("ease-in-out", Easing::EaseInOut),
    ("sine", Easing::Sine),
];

impl Easing {
    pub fn is_linear(&self) -> bool {
        *self == Easing::Linear
    }

    pub(crate) fn problem(&self) -> Option<&'static str> {
        match *self {
            Easing::Exponential { rate }
                if !rate.is_finite() || rate == 0.0 || rate.abs() > 100.0 =>
            {
                Some("`rate` must be between -100 and 100 and not 0")
            }
            Easing::Steps { count } if !(1..=1000).contains(&count) => {
                Some("`count` must be between 1 and 1000")
            }
            Easing::CubicBezier { points: [x1, y1, x2, y2] }
                if !(0.0..=1.0).contains(&x1)
                    || !(0.0..=1.0).contains(&x2)
                    || !(0.0..=1.0).contains(&y1)
                    || !(0.0..=1.0).contains(&y2) =>
            {
                Some("`points` must all be between 0 and 1")
            }
            _ => None,
        }
    }

    pub fn apply(&self, p: f64) -> f64 {
        let p = p.clamp(0.0, 1.0);
        match *self {
            Easing::Linear => p,
            Easing::Hold => {
                if p >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
            Easing::EaseIn => p * p,
            Easing::EaseOut => p * (2.0 - p),
            Easing::EaseInOut => p * p * (3.0 - 2.0 * p),
            Easing::Sine => 0.5 - 0.5 * (std::f64::consts::PI * p).cos(),
            Easing::Exponential { rate } => (1.0 - (-rate * p).exp()) / (1.0 - (-rate).exp()),
            Easing::Steps { count } => (p * f64::from(count)).floor() / f64::from(count),
            Easing::CubicBezier { points: [x1, y1, x2, y2] } => {
                let axis = |a: f64, b: f64, s: f64| {
                    let r = 1.0 - s;
                    3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
                };
                // x(s) is monotonic for control points in 0..=1, so bisection always converges.
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..40 {
                    let mid = 0.5 * (lo + hi);
                    if axis(x1, x2, mid) < p { lo = mid } else { hi = mid }
                }
                axis(y1, y2, 0.5 * (lo + hi))
            }
        }
    }
}

impl Serialize for Easing {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match *self {
            Easing::Exponential { rate } => Parametric::Exponential { rate }.serialize(s),
            Easing::Steps { count } => Parametric::Steps { count }.serialize(s),
            Easing::CubicBezier { points } => Parametric::CubicBezier { points }.serialize(s),
            named => {
                let name = NAMED.iter().find(|(_, e)| *e == named).map_or("linear", |(n, _)| n);
                s.serialize_str(name)
            }
        }
    }
}

impl<'de> Deserialize<'de> for Easing {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(name) => NAMED
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, e)| *e)
                .ok_or_else(|| D::Error::custom(format!("unknown easing `{name}`"))),
            object => Ok(match serde_json::from_value(object).map_err(D::Error::custom)? {
                Parametric::Exponential { rate } => Easing::Exponential { rate },
                Parametric::Steps { count } => Easing::Steps { count },
                Parametric::CubicBezier { points } => Easing::CubicBezier { points },
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_easing_starts_at_zero_and_ends_at_one() {
        let parametric = [
            Easing::Exponential { rate: 2.1 },
            Easing::Exponential { rate: -4.0 },
            Easing::Steps { count: 4 },
            Easing::CubicBezier { points: [0.25, 0.1, 0.25, 1.0] },
        ];
        for e in NAMED.iter().map(|(_, e)| *e).chain(parametric) {
            assert!(e.apply(0.0).abs() < 1e-9, "{e:?}");
            assert!((e.apply(1.0) - 1.0).abs() < 1e-9, "{e:?}");
            let json = serde_json::to_string(&e).unwrap();
            assert_eq!(serde_json::from_str::<Easing>(&json).unwrap(), e, "{json}");
        }
    }
}
