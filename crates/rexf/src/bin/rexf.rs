//! `rexf`: checks REXF files and prints the colours they produce.

use rexf::{Document, Error, Sampler, Severity, Values};
use std::process::ExitCode;

const USAGE: &str = "usage:
  rexf validate FILE...            check files; exits 1 if any has an error
  rexf sample FILE T [X Y]         print the colour T seconds in, at X,Y (default 0.5 0.5)
  rexf format FILE                 print the file in canonical form";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["validate", files @ ..] if !files.is_empty() => Ok(validate(files)),
        ["sample", file, t] => sample(file, t, "0.5", "0.5"),
        ["sample", file, t, x, y] => sample(file, t, x, y),
        ["format", file] => load(file).map(|d| {
            print!("{}", d.to_json());
            true
        }),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

fn read(file: &str) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))
}

fn load(file: &str) -> Result<Document, String> {
    Document::from_json(&read(file)?).map_err(|e| format!("{file}: {e}"))
}

fn validate(files: &[&str]) -> bool {
    let mut ok = true;
    for file in files {
        let issues = match read(file).map(|s| Document::check(&s)) {
            Ok(Ok((_, issues))) => issues,
            Ok(Err(Error::Invalid(issues))) => issues,
            Ok(Err(e)) => {
                println!("{file}: error: {e}");
                ok = false;
                continue;
            }
            Err(e) => {
                println!("{e}");
                ok = false;
                continue;
            }
        };
        for issue in &issues {
            let kind = if issue.severity == Severity::Error { "error" } else { "warning" };
            println!("{file}: {kind}: {issue}");
        }
        if issues.iter().any(|i| i.severity == Severity::Error) {
            ok = false;
        } else {
            println!("{file}: ok");
        }
    }
    ok
}

fn sample(file: &str, t: &str, x: &str, y: &str) -> Result<bool, String> {
    let number = |s: &str| s.parse::<f64>().map_err(|_| format!("`{s}` is not a number"));
    let mut sampler = Sampler::new(&load(file)?, &Values::new()).map_err(|e| e.to_string())?;
    sampler.set_time(number(t)?);
    println!("{}", sampler.color(number(x)?, number(y)?));
    Ok(true)
}
