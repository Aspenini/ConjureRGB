//! Semantic checks (§11): everything a JSON shape check cannot see.

use crate::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The document must be rejected.
    Error,
    /// The document plays, but something in it has no effect or may surprise.
    Warning,
}

/// One finding, with the path of the member it is about, such as `layers[0].opacity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// Limits every reader supports and no document may exceed (§11.2).
/// Limits of §11.2.
pub const MAX_LAYERS: usize = 32;
const MAX_PARAMETERS: usize = 32;
pub const MAX_STOPS: usize = 64;
const MAX_KEYFRAMES: usize = 256;
const MAX_REPEAT: u32 = 1000;
const MAX_DURATION: f64 = 86_400.0;
const MAX_MAGNITUDE: f64 = 1_000_000.0;

pub(crate) fn version_issue(raw: &serde_json::Value) -> Option<Issue> {
    let issue =
        |message: String| Some(Issue { severity: Severity::Error, path: "rexf".into(), message });
    let Some(version) = raw.get("rexf").and_then(|v| v.as_str()) else {
        return issue("missing; every document states its specification version".into());
    };
    let number = |s: &str| {
        (!s.is_empty() && s.len() < 6 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    match version.split_once('.').map(|(a, b)| (number(a), number(b))) {
        Some((Some(1), Some(_))) => None,
        Some((Some(_), Some(_))) => {
            issue(format!("version {version} is not supported; this reader supports 1.x"))
        }
        _ => issue(format!("`{version}` is not a version; write \"{VERSION}\"")),
    }
}

/// Warns about members that parsing ignored: usually a typo.
pub(crate) fn unknown_members(raw: &serde_json::Value, known: &Document, out: &mut Vec<Issue>) {
    // Members equal to their default are dropped when writing, so ask for the names instead.
    const NAMES: &[&str] = &[
        "rexf",
        "metadata",
        "colorSpace",
        "duration",
        "loop",
        "parameters",
        "palettes",
        "background",
        "layers",
        "extensionsUsed",
        "extensionsRequired",
        "extensions",
        "name",
        "id",
        "description",
        "authors",
        "license",
        "version",
        "tags",
        "url",
        "mode",
        "count",
        "label",
        "type",
        "min",
        "max",
        "default",
        "step",
        "unit",
        "options",
        "value",
        "minStops",
        "maxStops",
        "color",
        "at",
        "stops",
        "interpolation",
        "easing",
        "wrap",
        "param",
        "scale",
        "offset",
        "palette",
        "keyframes",
        "repeat",
        "opacity",
        "blend",
        "visible",
        "shape",
        "angle",
        "frequency",
        "phase",
        "center",
        "rate",
        "points",
    ];
    fn walk(v: &serde_json::Value, path: &str, known: &Document, out: &mut Vec<Issue>) {
        match v {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    let at = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                    if at == "extensions" {
                        continue;
                    }
                    let named = path == "palettes" && known.palettes.contains_key(key);
                    if !named && !NAMES.contains(&key.as_str()) {
                        out.push(Issue {
                            severity: Severity::Warning,
                            path: at,
                            message: "unknown member; it is ignored".into(),
                        });
                        continue;
                    }
                    walk(child, &at, known, out);
                }
            }
            serde_json::Value::Array(items) => {
                for (i, child) in items.iter().enumerate() {
                    walk(child, &format!("{path}[{i}]"), known, out);
                }
            }
            _ => {}
        }
    }
    walk(raw, "", known, out);
}

/// What a parameter can be used as.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Number,
    Color,
    Palette,
}

struct Checker<'a> {
    doc: &'a Document,
    issues: Vec<Issue>,
    used: BTreeSet<&'a str>,
}

impl Document {
    /// Every rule violation and oddity in the document. Empty for a clean one.
    pub fn validate(&self) -> Vec<Issue> {
        let mut c = Checker { doc: self, issues: Vec::new(), used: BTreeSet::new() };
        c.document();
        c.issues
    }
}

impl<'a> Checker<'a> {
    fn push(&mut self, severity: Severity, path: &str, message: impl Into<String>) {
        self.issues.push(Issue { severity, path: path.into(), message: message.into() });
    }

    fn error(&mut self, path: &str, message: impl Into<String>) {
        self.push(Severity::Error, path, message);
    }

    fn finite(&mut self, path: &str, v: f64) {
        if !v.is_finite() || v.abs() > MAX_MAGNITUDE {
            self.error(path, "must be a number between -1000000 and 1000000");
        }
    }

    fn document(&mut self) {
        let doc = self.doc;
        if doc.metadata.name.trim().is_empty() {
            self.error("metadata.name", "must not be empty");
        }
        if doc.metadata.license.is_none() {
            self.push(
                Severity::Warning,
                "metadata.license",
                "missing; others cannot tell whether they may share this effect",
            );
        }
        if !(doc.duration > 0.0 && doc.duration <= MAX_DURATION) {
            self.error("duration", "must be greater than 0 and at most 86400 seconds");
        }
        if doc.looping.count == Some(0) {
            self.error("loop.count", "must be at least 1");
        }
        for name in &doc.extensions_required {
            self.error(
                "extensionsRequired",
                format!("this reader does not support the required extension `{name}`"),
            );
        }
        if doc.parameters.len() > MAX_PARAMETERS {
            self.error("parameters", format!("at most {MAX_PARAMETERS} are allowed"));
        }
        let mut seen = BTreeSet::new();
        for (i, p) in doc.parameters.iter().enumerate() {
            let path = format!("parameters[{i}]");
            if !is_identifier(&p.id) {
                self.error(
                    &format!("{path}.id"),
                    "must be 1 to 64 of a-z, A-Z, 0-9, `-` and `_`, starting with a letter",
                );
            }
            if !seen.insert(p.id.as_str()) {
                self.error(&format!("{path}.id"), format!("`{}` is already used", p.id));
            }
            self.parameter(&path, &p.kind);
        }
        for (name, palette) in &doc.palettes {
            self.palette(&format!("palettes.{name}"), palette);
        }
        if let Some(background) = &doc.background {
            self.color("background", background, false);
        }
        if doc.layers.is_empty() || doc.layers.len() > MAX_LAYERS {
            self.error("layers", format!("must hold between 1 and {MAX_LAYERS} layers"));
        }
        for (i, layer) in doc.layers.iter().enumerate() {
            let path = format!("layers[{i}]");
            self.number(&format!("{path}.opacity"), &layer.opacity, false);
            self.number(&format!("{path}.visible"), &layer.visible, true);
            match &layer.kind {
                LayerKind::Solid { color } => self.color(&format!("{path}.color"), color, false),
                LayerKind::Gradient(g) => {
                    self.palette_source(&format!("{path}.palette"), &g.palette);
                    self.number(&format!("{path}.angle"), &g.angle, false);
                    self.number(&format!("{path}.frequency"), &g.frequency, false);
                    self.number(&format!("{path}.phase"), &g.phase, false);
                    self.number(&format!("{path}.center[0]"), &g.center[0], false);
                    self.number(&format!("{path}.center[1]"), &g.center[1], false);
                }
            }
        }
        doc.extensions.values().for_each(|data| self.mentioned(data));
        for (i, p) in doc.parameters.iter().enumerate() {
            if !self.used.contains(p.id.as_str()) {
                self.push(
                    Severity::Warning,
                    &format!("parameters[{i}]"),
                    format!("`{}` is never used", p.id),
                );
            }
        }
    }

    /// Finds `{ "param": id }` in an extension's data, whatever the extension is.
    fn mentioned(&mut self, data: &'a serde_json::Value) {
        match data {
            serde_json::Value::Object(members) => {
                if let Some(id) = members.get("param").and_then(|id| id.as_str()) {
                    self.used.insert(id);
                }
                members.values().for_each(|v| self.mentioned(v));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| self.mentioned(v)),
            _ => {}
        }
    }

    fn parameter(&mut self, path: &str, kind: &ParameterKind) {
        match kind {
            ParameterKind::Number { min, max, default, step, .. } => {
                self.finite(&format!("{path}.min"), *min);
                self.finite(&format!("{path}.max"), *max);
                if min >= max {
                    self.error(&format!("{path}.min"), "must be less than `max`");
                } else if !(*min..=*max).contains(default) {
                    self.error(&format!("{path}.default"), "must lie between `min` and `max`");
                }
                if step.is_some_and(|s| s <= 0.0 || !s.is_finite()) {
                    self.error(&format!("{path}.step"), "must be greater than 0");
                }
            }
            ParameterKind::Choice { options, default } => {
                let ids: BTreeSet<_> = options.iter().map(|o| o.id.as_str()).collect();
                if options.is_empty() || options.len() > 32 || ids.len() != options.len() {
                    self.error(
                        &format!("{path}.options"),
                        "must hold 1 to 32 options with distinct ids",
                    );
                }
                if !ids.contains(default.as_str()) {
                    self.error(
                        &format!("{path}.default"),
                        format!("`{default}` is not one of the options"),
                    );
                }
                for (i, o) in options.iter().enumerate() {
                    self.finite(&format!("{path}.options[{i}].value"), o.value);
                }
            }
            ParameterKind::Palette { default, min_stops, max_stops } => {
                self.stops(&format!("{path}.default"), default);
                let (lo, hi) = (min_stops.unwrap_or(1), max_stops.unwrap_or(MAX_STOPS));
                if lo < 1 || hi > MAX_STOPS || lo > hi || !(lo..=hi).contains(&default.len()) {
                    self.error(
                        path,
                        "`minStops`, `maxStops` and the default's length do not agree",
                    );
                }
            }
            ParameterKind::Boolean { .. } | ParameterKind::Color { .. } => {}
        }
    }

    fn stops(&mut self, path: &str, stops: &[Stop]) {
        if let Some(message) = stops_problem(stops) {
            self.error(path, message);
        }
    }

    fn palette(&mut self, path: &str, p: &'a Palette) {
        match &p.stops {
            Stops::List(list) => self.stops(&format!("{path}.stops"), list),
            Stops::Parameter(id) => self.reference(&format!("{path}.stops"), id, Role::Palette),
        }
        self.easing(&format!("{path}.easing"), &p.easing);
    }

    fn palette_source(&mut self, path: &str, p: &'a PaletteSource) {
        match p {
            PaletteSource::Named(name) if !self.doc.palettes.contains_key(name) => {
                self.error(path, format!("there is no palette named `{name}`"));
            }
            PaletteSource::Named(_) => {}
            PaletteSource::Inline(p) => self.palette(path, p),
        }
    }

    fn easing(&mut self, path: &str, e: &Easing) {
        if let Some(message) = e.problem() {
            self.error(path, message);
        }
    }

    fn reference(&mut self, path: &str, id: &'a str, role: Role) {
        self.used.insert(id);
        let Some(p) = self.doc.parameters.iter().find(|p| p.id == id) else {
            return self.error(path, format!("there is no parameter `{id}`"));
        };
        let actual = match p.kind {
            ParameterKind::Number { .. }
            | ParameterKind::Boolean { .. }
            | ParameterKind::Choice { .. } => Role::Number,
            ParameterKind::Color { .. } => Role::Color,
            ParameterKind::Palette { .. } => Role::Palette,
        };
        if actual != role {
            self.error(path, format!("parameter `{id}` has the wrong type for this member"));
        }
    }

    fn number(&mut self, path: &str, n: &'a Number, nested: bool) {
        match n {
            Number::Constant(v) => self.finite(path, *v),
            Number::Parameter(p) => {
                self.finite(&format!("{path}.scale"), p.scale);
                self.finite(&format!("{path}.offset"), p.offset);
                self.reference(path, &p.param, Role::Number);
            }
            Number::Track(_) if nested => self.error(path, "keyframes cannot be nested"),
            Number::Track(t) => {
                self.track(path, t);
                for (i, k) in t.keyframes.iter().enumerate() {
                    self.number(&format!("{path}.keyframes[{i}].value"), &k.value, true);
                }
            }
        }
    }

    fn color(&mut self, path: &str, c: &'a ColorSource, nested: bool) {
        match c {
            ColorSource::Constant(_) => {}
            ColorSource::Parameter(id) => self.reference(path, id, Role::Color),
            ColorSource::Palette(p) => {
                self.palette_source(&format!("{path}.palette"), &p.palette);
                self.number(&format!("{path}.at"), &p.at, nested);
            }
            ColorSource::Track(_) if nested => self.error(path, "keyframes cannot be nested"),
            ColorSource::Track(t) => {
                self.track(path, t);
                for (i, k) in t.keyframes.iter().enumerate() {
                    self.color(&format!("{path}.keyframes[{i}].value"), &k.value, true);
                }
            }
        }
    }

    fn track<T>(&mut self, path: &str, t: &Track<T>) {
        if t.keyframes.is_empty() || t.keyframes.len() > MAX_KEYFRAMES {
            self.error(
                &format!("{path}.keyframes"),
                format!("must hold between 1 and {MAX_KEYFRAMES} keyframes"),
            );
        }
        if !(1..=MAX_REPEAT).contains(&t.repeat) {
            self.error(&format!("{path}.repeat"), format!("must be between 1 and {MAX_REPEAT}"));
        }
        let mut previous = 0.0;
        for (i, k) in t.keyframes.iter().enumerate() {
            let at = format!("{path}.keyframes[{i}].at");
            if !(0.0..=1.0).contains(&k.at) {
                self.error(&at, "must be between 0 and 1");
            } else if k.at < previous {
                self.error(&at, "must not come before the previous keyframe");
            }
            previous = k.at;
            self.easing(&format!("{path}.keyframes[{i}].easing"), &k.easing);
        }
    }
}

pub(crate) fn stops_problem(stops: &[Stop]) -> Option<String> {
    if stops.is_empty() || stops.len() > MAX_STOPS {
        return Some(format!("must hold between 1 and {MAX_STOPS} colours"));
    }
    let pinned = stops.iter().filter(|s| s.at.is_some()).count();
    if pinned != 0 && pinned != stops.len() {
        return Some("either every colour has a position or none does".into());
    }
    let positions: Vec<f64> = stops.iter().filter_map(|s| s.at).collect();
    if positions.iter().any(|p| !(0.0..=1.0).contains(p)) {
        return Some("positions must be between 0 and 1".into());
    }
    if positions.windows(2).any(|w| w[0] > w[1]) {
        return Some("positions must not decrease".into());
    }
    None
}

fn is_identifier(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
