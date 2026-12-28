//! Reference implementation of **REXF**, the RGB Effect Exchange Format.
//!
//! REXF is a declarative, application- and hardware-independent description of an RGB lighting
//! effect. The normative text is `spec/rexf/SPECIFICATION.md`; section numbers in this crate's
//! comments refer to it.
//!
//! ```
//! let source = r##"{
//!   "rexf": "1.0",
//!   "metadata": { "name": "Red" },
//!   "duration": 1,
//!   "layers": [{ "type": "solid", "color": "#ff0000" }]
//! }"##;
//! let document = rexf::Document::from_json(source).unwrap();
//! let mut sampler = rexf::Sampler::new(&document, &rexf::Values::new()).unwrap();
//! sampler.set_time(0.25);
//! assert_eq!(sampler.rgb8(0.5, 0.5), [255, 0, 0]);
//! ```

#![forbid(unsafe_code)]

mod color;
mod easing;
mod model;
mod sampler;
mod validate;

pub use color::{Color, InterpolationSpace, ParseColorError};
pub use easing::Easing;
pub use model::*;
pub use sampler::Sampler;
pub use validate::{Issue, MAX_LAYERS, MAX_STOPS, Severity};

/// The specification version this crate writes and fully understands.
pub const VERSION: &str = "1.0";
/// The file extension, without the dot.
pub const EXTENSION: &str = "rexf";
/// Largest document a reader has to accept, in bytes (§3).
pub const MAX_BYTES: usize = 1024 * 1024;

/// Why a document could not be used.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The file is larger than [`MAX_BYTES`].
    TooLarge(usize),
    /// Not JSON, or JSON of the wrong shape.
    Syntax(String),
    /// Well-formed, but it breaks one or more rules of the specification.
    Invalid(Vec<Issue>),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::TooLarge(n) => write!(f, "the file is {n} bytes; the limit is {MAX_BYTES}"),
            Error::Syntax(e) => write!(f, "not a REXF document: {e}"),
            Error::Invalid(issues) => {
                for (i, issue) in issues.iter().enumerate() {
                    if i > 0 {
                        f.write_str("; ")?;
                    }
                    write!(f, "{issue}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {}

impl Document {
    /// Parses and validates a document. Only a document with no errors is returned.
    pub fn from_json(source: &str) -> Result<Self, Error> {
        let (document, issues) = Self::check(source)?;
        let errors: Vec<_> = issues.into_iter().filter(|i| i.severity == Severity::Error).collect();
        if errors.is_empty() { Ok(document) } else { Err(Error::Invalid(errors)) }
    }

    /// Parses a document and returns it with every error and warning found in it.
    pub fn check(source: &str) -> Result<(Self, Vec<Issue>), Error> {
        if source.len() > MAX_BYTES {
            return Err(Error::TooLarge(source.len()));
        }
        // A byte-order mark is tolerated on input and never written (§3).
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let raw: serde_json::Value =
            serde_json::from_str(source).map_err(|e| Error::Syntax(e.to_string()))?;
        // The version is checked before the shape: a 2.x file should say so, not fail obscurely.
        if let Some(issue) = validate::version_issue(&raw) {
            return Err(Error::Invalid(vec![issue]));
        }
        let document: Document =
            serde_json::from_str(source).map_err(|e| Error::Syntax(e.to_string()))?;
        let mut issues = document.validate();
        validate::unknown_members(&raw, &document, &mut issues);
        Ok((document, issues))
    }

    /// Serializes the document as indented JSON ending in a newline.
    pub fn to_json(&self) -> String {
        let mut out = serde_json::to_string_pretty(self).expect("a document always serializes");
        out.push('\n');
        out
    }
}
