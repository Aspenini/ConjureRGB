//! Runs the language-neutral conformance data against this implementation.

use rexf::{Document, Sampler, Values};
use serde_json::Value as Json;
use std::path::{Path, PathBuf};

fn spec() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/rexf")
}

fn data() -> Json {
    let text = std::fs::read_to_string(spec().join("conformance/cases.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn expected_colors() {
    let data = data();
    let tolerance = data["tolerance"].as_u64().unwrap() as u8;
    let (mut samples, mut exact, mut failures) = (0, 0, Vec::new());
    for case in data["cases"].as_array().unwrap() {
        let source = match case["file"].as_str() {
            Some(f) => std::fs::read_to_string(spec().join("conformance").join(f)).unwrap(),
            None => case["document"].to_string(),
        };
        let document =
            Document::from_json(&source).unwrap_or_else(|e| panic!("{}: {e}", case["name"]));
        let values: Values = match &case["parameters"] {
            Json::Null => Values::new(),
            v => serde_json::from_value(v.clone()).unwrap(),
        };
        let mut sampler = Sampler::new(&document, &values).unwrap();
        for sample in case["samples"].as_array().unwrap() {
            let n = |i: usize| sample[i].as_f64().unwrap();
            let want = sample[3].as_str().unwrap().parse::<rexf::Color>().unwrap().to_rgb8();
            sampler.set_time(n(0));
            let got = sampler.rgb8(n(1), n(2));
            samples += 1;
            exact += u32::from(got == want);
            if got.iter().zip(want).any(|(a, b)| a.abs_diff(b) > tolerance) {
                failures.push(format!("{} at {sample}: got {got:?}, want {want:?}", case["name"]));
            }
        }
    }
    println!("{samples} samples, {exact} exact");
    assert!(samples > 200);
    assert!(
        failures.is_empty(),
        "{} of {samples} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn invalid_documents_are_rejected() {
    for case in data()["invalid"].as_array().unwrap() {
        let result = Document::from_json(&case["document"].to_string());
        assert!(result.is_err(), "{} was accepted", case["name"]);
    }
}

#[test]
fn documents_survive_a_round_trip() {
    for entry in std::fs::read_dir(spec().join("examples")).unwrap() {
        let path = entry.unwrap().path();
        let document = Document::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(Document::from_json(&document.to_json()).unwrap(), document, "{path:?}");
    }
}

#[test]
fn unknown_members_warn_but_play() {
    let source = r##"{"rexf":"1.7","metadata":{"name":"x","license":"CC0-1.0"},"duration":1,"sparkle":true,
        "layers":[{"type":"solid","color":"#010203","glitter":9}]}"##;
    let (document, issues) = Document::check(source).unwrap();
    let paths: Vec<_> = issues.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, ["layers[0].glitter", "sparkle"]);
    assert_eq!(Sampler::new(&document, &Values::new()).unwrap().rgb8(0.0, 0.0), [1, 2, 3]);
}

#[test]
fn hostile_input_is_refused_without_panicking() {
    let deep = "[".repeat(100_000);
    let huge = " ".repeat(rexf::MAX_BYTES + 1);
    for source in ["", "null", "[]", "{}", "{\"rexf\":1}", deep.as_str(), huge.as_str()] {
        assert!(Document::from_json(source).is_err());
    }
}
