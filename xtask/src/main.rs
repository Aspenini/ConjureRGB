//! Project tasks, run with `cargo xtask <task>`.

use serde_json::Value;
use std::collections::HashSet;
use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs};

const HELP: &str = "\
cargo xtask package    Build the release programs into target/dist/windows";

const TARGET: &str = "x86_64-pc-windows-msvc";
/// The packages that are shipped, and the program each one makes.
const PROGRAMS: [(&str, &str); 3] =
    [("rgb-gui", "ConjureRGB.exe"), ("rgb-daemon", "conjured.exe"), ("rgb-cli", "conjure.exe")];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let done = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["package"] => package(),
        [] | ["help" | "--help" | "-h"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(format!("unknown task: {}\n\n{HELP}", arguments.join(" ")).into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Puts everything needed to run the programs in `target/dist/windows`.
fn package() -> Result<()> {
    let shipped = PROGRAMS.iter().flat_map(|(package, _)| ["--package", package]);
    if !cargo(["build", "--release"].into_iter().chain(shipped)).status()?.success() {
        return Err("the build failed".into());
    }

    let metadata =
        output(&mut cargo(["metadata", "--format-version=1", "--filter-platform", TARGET]))?;
    let metadata: Value = serde_json::from_str(&metadata)?;
    let target = Path::new(text(&metadata, "target_directory")?);
    let out = target.join("dist").join("windows");
    fs::create_dir_all(&out)?;

    for (_, program) in PROGRAMS {
        copy(&target.join("release").join(program), &out)?;
    }
    for document in ["LICENSE", "README.md"] {
        copy(&root().join(document), &out)?;
    }
    fs::write(out.join("THIRD-PARTY-LICENSES.txt"), third_party_licenses(&metadata)?)?;

    println!("{}", out.display());
    let mut files = fs::read_dir(&out)?.collect::<std::io::Result<Vec<_>>>()?;
    files.sort_by_key(|f| f.file_name());
    for file in files {
        println!("{:>12}  {}", file.metadata()?.len(), file.file_name().display());
    }
    Ok(())
}

/// The license texts of every library that is compiled in, each text once.
fn third_party_licenses(metadata: &Value) -> Result<String> {
    let used = compiled_in()?;
    let mut packages = Vec::new();
    for package in metadata["packages"].as_array().ok_or("cargo metadata lists no packages")? {
        let id = (text(package, "name")?, text(package, "version")?);
        // Packages without a source are this project's own.
        if !package["source"].is_null() && used.contains(&format!("{} v{}", id.0, id.1)) {
            packages.push((id, package));
        }
    }
    packages.sort_by_key(|(id, _)| *id);

    let mut texts: Vec<(String, Vec<String>)> = Vec::new();
    for ((name, version), package) in packages {
        let declared = package["license"].as_str().unwrap_or("not declared");
        let mut license = Vec::new();
        for file in license_files(name, Path::new(text(package, "manifest_path")?))? {
            let bytes = fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let content = String::from_utf8_lossy(&bytes);
            license.push(content.trim_start_matches('\u{feff}').trim().to_string());
        }
        let license = if license.is_empty() {
            format!("No license file; declared license: {declared}")
        } else {
            license.join("\n\n")
        };
        let library = format!("{name} {version} ({declared})");
        match texts.iter_mut().find(|(known, _)| *known == license) {
            Some((_, libraries)) => libraries.push(library),
            None => texts.push((license, vec![library])),
        }
    }

    let rule = "=".repeat(80);
    let sections: Vec<String> = texts
        .iter()
        .map(|(license, libraries)| {
            format!("{rule}\n{}\n{rule}\n\n{license}\n", libraries.join("\n"))
        })
        .collect();
    Ok(sections.join("\n"))
}

/// The libraries that end up in the programs, as `name vVersion`. Build and test tools do not.
fn compiled_in() -> Result<HashSet<String>> {
    let shipped = PROGRAMS.iter().flat_map(|(package, _)| ["--package", package]);
    let options =
        ["tree", "--target", TARGET, "--edges", "normal", "--prefix", "none", "--format", "{p}"];
    let tree = output(&mut cargo(options.into_iter().chain(shipped)))?;
    Ok(tree
        .lines()
        .filter_map(|line| {
            let mut words = line.split(' ');
            Some(format!("{} {}", words.next()?, words.next()?))
        })
        .collect())
}

fn license_files(package: &str, manifest: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    // A library in a shared repository keeps its license at the top of it, so look upwards until
    // the folder where cargo keeps its downloads.
    for folder in manifest.ancestors().skip(1) {
        let downloads = ["checkouts", "src"].map(OsStr::new);
        if !files.is_empty() || folder.file_name().is_none_or(|name| downloads.contains(&name)) {
            break;
        }
        files = files_in(folder, is_license)?;
    }
    // The fonts come with licenses of their own.
    if package == "rune-text-fonts" {
        let assets = manifest.with_file_name("assets");
        let fonts = files_in(&assets, |name| name.ends_with("-LICENSE.TXT"))?;
        if fonts.is_empty() {
            return Err(format!("no font licenses in {}", assets.display()).into());
        }
        files.extend(fonts);
    }
    Ok(files)
}

/// Whether a file name, in upper case, is that of a license or notice.
fn is_license(name: &str) -> bool {
    ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "THIRD_PARTY", "THIRD-PARTY"]
        .iter()
        .any(|start| name.starts_with(start))
}

/// The files in a folder whose name, in upper case, is wanted.
fn files_in(folder: &Path, wanted: impl Fn(&str) -> bool) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_uppercase();
        if entry.file_type()?.is_file() && wanted(&name) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is a folder in the workspace")
}

fn cargo<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or("cargo".into()));
    command.args(arguments).current_dir(root());
    command
}

fn output(command: &mut Command) -> Result<String> {
    let output = command.stderr(Stdio::inherit()).output()?;
    if !output.status.success() {
        return Err(format!("{command:?} failed").into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

fn copy(file: &Path, folder: &Path) -> Result<()> {
    let to = folder.join(file.file_name().ok_or("not a file")?);
    fs::copy(file, &to)
        .map_err(|e| format!("cannot copy {} to {}: {e}", file.display(), to.display()))?;
    Ok(())
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().ok_or_else(|| format!("cargo metadata has no {key}").into())
}
