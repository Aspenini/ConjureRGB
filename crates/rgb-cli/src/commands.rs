use rexf::{ParameterKind, Value};
use rgb_core::Paths;
use rgb_core::hardware::{Hardware, Next};
use rgb_core::ipc::*;
use rgb_core::*;
use rgb_devices::recording;
use rgb_platform_windows::{Client, picture, start_engine};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const HELP: &str = "\
ConjureRGB command line

  conjure status                      What the engine is doing
  conjure start | stop                Start the engine, or quit it gracefully
  conjure devices                     Devices and their ids
  conjure enable <device>             Let ConjureRGB control a device
      --accept-experimental             Confirm a driver not yet proven on that hardware
  conjure disable <device>            Give a device up
  conjure identify <device>           Flash an enabled device
  conjure test <device> [color | off] Show plain red, green, blue and amber, or only one of them
  conjure rescan                      Look for devices again

  conjure profiles                    Saved setups; changes go into the one in use
  conjure profile <name>              Use another profile
  conjure profile add <name>          Start a new one from the current setup
  conjure profile rename <name>       Rename the one in use
  conjure profile delete <name>

  conjure effects                     Effects and their parameters
  conjure apply <effect | file.rexf>  Play an effect; a file is imported first
  conjure set <parameter> <value>     Change a parameter of the current effect
  conjure reset [parameter]           Undo changes to the current effect, or to one parameter
  conjure speed <0.1-4>               The current effect's speed
  conjure listen [app | everything]   Whose sound to follow; alone, lists the apps
  conjure brightness <0-100> [device] The current effect's, or one device's
  conjure play | pause

  conjure validate <file.rexf>...     Check effect files; needs no engine
  conjure diagnostics                 A report for troubleshooting

  conjure hardware                    What is known about this PC's devices, supported or not
  conjure hardware <new file.json>    Save that as a report, to have a device supported
      --about=<ids>                     The devices it is about, such as 1234:ABCD,1234:ABCE, or
                                        all for every one that is not supported
      --note=<text>                     Which lights it has, and what you did in the recording
      --ask                             Ask devices of known kinds about their lights; changes nothing
      --recording=<file.pcapng>         USB traffic of the device's own software, from Wireshark

Add --json to status, devices or effects for machine-readable output.
Devices can be named by number, id, or part of their name. Palettes are colors separated by
commas: conjure set colors '#ff0080,#00d0ff'
or the main colors of a picture: conjure set colors photo.jpg
";

pub fn run(arguments: &[String]) -> Result<(), String> {
    let mut flags = Vec::new();
    let mut words = Vec::new();
    for a in arguments {
        if a.starts_with("--") { flags.push(a.as_str()) } else { words.push(a.as_str()) }
    }
    // Options with a value, which only `hardware` has.
    let mut values = Vec::new();
    flags.retain(|f| f.split_once('=').map(|pair| values.push(pair)).is_none());
    let json = flags.contains(&"--json");
    let accept_experimental = flags.contains(&"--accept-experimental");
    let known = ["--json", "--accept-experimental", "--ask", "--help", "--version"];
    let known_values = ["--about", "--note", "--recording"];
    let reports = words.first() == Some(&"hardware");
    let unknown = flags.iter().find(|f| !known.contains(f) || (**f == "--ask" && !reports));
    let unknown_value = values.iter().map(|(name, _)| name);
    let unknown_value = unknown_value.into_iter().find(|n| !known_values.contains(n) || !reports);
    if let Some(unknown) = unknown.or(unknown_value) {
        return Err(format!("unknown option {unknown}; see conjure --help"));
    }
    if flags.contains(&"--version") {
        println!("ConjureRGB {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if flags.contains(&"--help") || words.is_empty() {
        print!("{HELP}");
        return Ok(());
    }
    let paths = Paths::discover()?;
    match words.as_slice() {
        ["help"] => print!("{HELP}"),
        ["validate", files @ ..] if !files.is_empty() => return validate(files),
        ["start"] => {
            start_engine(&paths, &[]).map_err(|e| e.to_string())?;
            println!("The engine is running.");
        }
        ["stop"] => return stop(&paths),
        ["status"] => {
            let status = status(&mut connect(&paths)?)?;
            if json { print_json(&status) } else { print_status(&status) }
        }
        ["devices"] => {
            let status = status(&mut connect(&paths)?)?;
            if json { print_json(&status.devices) } else { print_devices(&status) }
        }
        ["effects"] => {
            let mut client = connect(&paths)?;
            let effects = effects(&mut client)?;
            if json { print_json(&effects) } else { print_effects(&effects, &status(&mut client)?) }
        }
        ["enable", device] => {
            let mut client = connect(&paths)?;
            let device = find_device(&mut client, device)?;
            let name = device.info.name.clone();
            let id = device.info.id.clone();
            let request = Request::SetDeviceEnabled {
                device: id.clone(),
                enabled: true,
                accept_experimental,
            };
            send(&mut client, request).map_err(|e| {
                let hint = "\nAdd --accept-experimental to confirm.";
                if e.contains("experimental") { e + hint } else { e }
            })?;
            return wait_for_start(&mut client, &id, &name);
        }
        ["disable", device] => {
            let mut client = connect(&paths)?;
            let device = find_device(&mut client, device)?.info;
            let request = Request::SetDeviceEnabled {
                device: device.id,
                enabled: false,
                accept_experimental: false,
            };
            send(&mut client, request)?;
            println!("{} is no longer controlled.", device.name);
        }
        ["identify", device] => {
            let mut client = connect(&paths)?;
            let device = find_device(&mut client, device)?.info;
            send(&mut client, Request::Identify { device: device.id })?;
            println!("{} is flashing.", device.name);
        }
        ["test", device, rest @ ..] if rest.len() < 2 => {
            let mut client = connect(&paths)?;
            let device = find_device(&mut client, device)?.info;
            let test = match rest.first() {
                None => Some(ColorTest::All),
                Some(&"off") => None,
                Some(name) => {
                    let color =
                        TestColor::ALL.into_iter().find(|c| c.label().eq_ignore_ascii_case(name));
                    Some(ColorTest::Only(color.ok_or("use red, green, blue, amber or off")?))
                }
            };
            send(&mut client, Request::TestColors { device: device.id, test })?;
            match test {
                None => println!("{} shows the effect again.", device.name),
                Some(ColorTest::Only(c)) => {
                    println!("{} shows only {}.", device.name, c.label().to_lowercase());
                }
                Some(ColorTest::All) => {
                    println!("{} shows red, green, blue, then amber.", device.name);
                }
            }
        }
        ["profiles"] => {
            let status = status(&mut connect(&paths)?)?;
            for name in &status.profiles {
                println!("{} {name}", if *name == status.profile { "*" } else { " " });
            }
        }
        ["profile", rest @ ..] if matches!(rest.len(), 1 | 2) => {
            let name = rest[rest.len() - 1].to_string();
            let request = match rest[..rest.len() - 1] {
                [] => Request::UseProfile { name },
                ["add"] => Request::AddProfile { name },
                ["rename"] => Request::RenameProfile { name },
                ["delete"] => Request::DeleteProfile { name },
                _ => {
                    return Err(
                        "use add, rename or delete, and put names with spaces in quotes".into()
                    );
                }
            };
            let mut client = connect(&paths)?;
            send(&mut client, request)?;
            println!("In use: {}", status(&mut client)?.profile);
        }
        ["rescan"] => {
            let mut client = connect(&paths)?;
            send(&mut client, Request::Rescan)?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let status = status(&mut client)?;
                if !status.scanning || Instant::now() > deadline {
                    print_devices(&status);
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        ["apply", what] => {
            let mut client = connect(&paths)?;
            if what.to_lowercase().ends_with(".rexf") {
                let source = std::fs::read_to_string(what).map_err(|e| format!("{what}: {e}"))?;
                match request(&mut client, Request::ImportEffect { source, select: true })? {
                    Response::Imported { warnings, .. } => {
                        warnings.iter().for_each(|w| println!("{w}"));
                    }
                    other => return Err(unexpected(&other)),
                }
            } else {
                change(
                    &mut client,
                    LightingChange { effect: Some((*what).into()), ..Default::default() },
                )?;
            }
            println!("Playing {}.", current_effect(&mut client)?.document.metadata.name);
        }
        ["set", parameter, value] => {
            let mut client = connect(&paths)?;
            let effect = current_effect(&mut client)?;
            let known = effect.document.parameters.iter().find(|p| p.id == *parameter);
            let known = known.ok_or_else(|| {
                let ids: Vec<_> =
                    effect.document.parameters.iter().map(|p| p.id.as_str()).collect();
                format!("{} has: {}", effect.document.metadata.name, ids.join(", "))
            })?;
            let value = Some(parse_value(&known.kind, value)?);
            let (effect, parameter) = (effect.id, (*parameter).into());
            send(&mut client, Request::SetParameter { effect, parameter, value })?;
        }
        ["reset", rest @ ..] if rest.len() < 2 => {
            let mut client = connect(&paths)?;
            let effect = current_effect(&mut client)?;
            let all = effect.document.parameters.iter().map(|p| p.id.clone());
            let which = rest.first().map_or_else(|| all.collect(), |p| vec![(*p).to_string()]);
            for parameter in which {
                let effect = effect.id.clone();
                send(&mut client, Request::SetParameter { effect, parameter, value: None })?;
            }
            if rest.is_empty() {
                let usual = status(&mut client)?.lighting.usual;
                let playback = LightingChange {
                    speed: Some(usual.speed),
                    brightness: Some(usual.brightness),
                    reverse: Some(usual.reverse),
                    ..Default::default()
                };
                change(&mut client, playback)?;
            }
        }
        ["listen"] => {
            let mut client = connect(&paths)?;
            let now = status(&mut client)?.lighting.listen;
            let mark = |on| if on { "*" } else { " " };
            println!("{} Everything this PC plays", mark(now == Listen::Everything));
            for app in sound_apps(&mut client)? {
                let on = matches!(&now, Listen::App(a) if a.file == app.file);
                println!("{} {} ({})", mark(on), app.name, app.file);
            }
            if let Listen::App(app) = &now {
                println!("Following only {}.", app.name);
            }
        }
        ["listen", what] => {
            let mut client = connect(&paths)?;
            let listen = if what.eq_ignore_ascii_case("everything") {
                Listen::Everything
            } else {
                let is_it = |a: &SoundApp| {
                    a.file.eq_ignore_ascii_case(what) || a.name.eq_ignore_ascii_case(what)
                };
                let app = sound_apps(&mut client)?.into_iter().find(is_it);
                Listen::App(app.ok_or("no app with that name has played sound yet")?)
            };
            change(&mut client, LightingChange { listen: Some(listen), ..Default::default() })?;
        }
        ["speed", value] => {
            let speed = within(value, *config::SPEED.start(), *config::SPEED.end())?;
            change(
                &mut connect(&paths)?,
                LightingChange { speed: Some(speed), ..Default::default() },
            )?;
        }
        ["brightness", value] => {
            let brightness = Some(within(value.trim_end_matches('%'), 0.0, 100.0)? / 100.0);
            change(&mut connect(&paths)?, LightingChange { brightness, ..Default::default() })?;
        }
        ["brightness", value, device] => {
            let brightness = within(value.trim_end_matches('%'), 0.0, 100.0)? / 100.0;
            let mut client = connect(&paths)?;
            let found = find_device(&mut client, device)?;
            let prefs = Box::new(config::DevicePrefs { brightness, ..found.prefs });
            send(&mut client, Request::SetDevicePrefs { device: found.info.id, prefs })?;
        }
        [word @ ("play" | "pause")] => {
            let paused = Some(*word == "pause");
            change(&mut connect(&paths)?, LightingChange { paused, ..Default::default() })?;
        }
        ["hardware", rest @ ..] if rest.len() < 2 => {
            let value = |name: &str| values.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
            let mut client = connect(&paths)?;
            let ask = flags.contains(&"--ask");
            let mut report = match request(&mut client, Request::Hardware { ask })? {
                Response::Hardware { report } => *report,
                other => return Err(unexpected(&other)),
            };
            let recording = value("--recording").map(Path::new);
            let all: Vec<String> = report.unsupported().into_iter().map(Into::into).collect();
            let about: Vec<&str> = match value("--about") {
                None => Vec::new(),
                Some("all") => all.iter().map(String::as_str).collect(),
                Some(ids) => ids.split(',').map(str::trim).collect(),
            };
            recording::complete(&mut report, &about, value("--note"), recording)?;
            match rest.first() {
                Some(file) => return save_report(&report, Path::new(file)),
                None if json => print!("{}", report.to_json()),
                None => print_hardware(&report),
            }
        }
        ["diagnostics"] => match request(&mut connect(&paths)?, Request::Diagnostics)? {
            Response::Diagnostics { report } => print!("{report}"),
            other => return Err(unexpected(&other)),
        },
        _ => return Err(format!("cannot understand \"{}\"; see conjure --help", words.join(" "))),
    }
    Ok(())
}

fn connect(paths: &Paths) -> Result<Client, String> {
    Client::connect(paths).map_err(|e| match e.kind() {
        ErrorKind::NotFound => "the engine is not running; start it with: conjure start".into(),
        _ => format!("cannot reach the engine: {e}"),
    })
}

fn request(client: &mut Client, request: Request) -> Result<Response, String> {
    match client.request(&request) {
        Ok(Response::Error { message }) => Err(message),
        Ok(response) => Ok(response),
        Err(e) => Err(format!("the engine did not answer: {e}")),
    }
}

fn unexpected(response: &Response) -> String {
    let _ = response;
    "the engine gave an unexpected answer; is it a different version?".into()
}

fn send(client: &mut Client, what: Request) -> Result<(), String> {
    request(client, what).map(drop)
}

fn change(client: &mut Client, change: LightingChange) -> Result<(), String> {
    send(client, Request::SetLighting { change })
}

fn status(client: &mut Client) -> Result<Status, String> {
    match request(client, Request::Status)? {
        Response::Status(status) => Ok(*status),
        other => Err(unexpected(&other)),
    }
}

fn effects(client: &mut Client) -> Result<Vec<EffectEntry>, String> {
    match request(client, Request::Effects)? {
        Response::Effects { effects } => Ok(effects),
        other => Err(unexpected(&other)),
    }
}

fn sound_apps(client: &mut Client) -> Result<Vec<SoundApp>, String> {
    match request(client, Request::SoundApps)? {
        Response::SoundApps { apps } => Ok(apps),
        other => Err(unexpected(&other)),
    }
}

fn current_effect(client: &mut Client) -> Result<EffectEntry, String> {
    let id = status(client)?.lighting.effect;
    effects(client)?.into_iter().find(|e| e.id == id).ok_or("no effect is selected".into())
}

fn within(text: &str, low: f64, high: f64) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(v) if (low..=high).contains(&v) => Ok(v),
        _ => Err(format!("{text} is not a number from {low} to {high}")),
    }
}

/// Finds a device by its number in the list, its id, or a part of its name only it has.
fn find_device(client: &mut Client, what: &str) -> Result<DeviceStatus, String> {
    let mut devices = status(client)?.devices;
    let by_number = what.parse::<usize>().ok().filter(|n| (1..=devices.len()).contains(n));
    let index = by_number.map(|n| n - 1).or(devices.iter().position(|d| d.info.id == what));
    if let Some(index) = index {
        return Ok(devices.swap_remove(index));
    }
    let wanted = what.to_lowercase();
    let full = |d: &DeviceStatus| format!("{} {}", d.info.manufacturer, d.info.name).to_lowercase();
    devices.retain(|d| full(d).contains(&wanted));
    match devices.len() {
        0 => Err(format!("no device matches \"{what}\"; see: conjure devices")),
        1 => Ok(devices.remove(0)),
        _ => Err(format!("\"{what}\" matches several devices; use a number from: conjure devices")),
    }
}

fn save_report(report: &Hardware, path: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| format!("{}: {e}", path.display());
    // Never in place of a file that is there.
    let mut file = std::fs::File::create_new(path).map_err(text)?;
    file.write_all(report.to_json().as_bytes()).map_err(text)?;
    println!("Saved {}. It lists the devices in this PC by model.", path.display());
    println!(
        "Serial numbers are left out where they can be recognized. It is plain text, so you can \
         read it before you send it to anyone."
    );
    let mut subjects = report.subjects();
    subjects.retain(|(id, ..)| report.about.iter().any(|a| a == id));
    match (subjects.as_slice(), &report.recording) {
        (_, Some(r)) => {
            println!("The recording has {} transfers over {} s.", r.transfers.len(), r.seconds);
        }
        ([], None) => println!("Add --about=<id> to say which device it is about."),
        ([(id, name, next)], None) => println!("{id} {name}: {}", next.advice()),
        (several, None) => {
            println!("It is about:");
            several.iter().for_each(|s| print_subject(*s));
        }
    }
    Ok(())
}

fn print_subject((id, name, next): (&str, &str, Next)) {
    println!("{id:<20}  {:<20}  {name}", next.label());
}

fn print_hardware(report: &Hardware) {
    println!("Mainboard   {} {}", report.board.maker, report.board.name);
    report.subjects().into_iter().for_each(print_subject);
    report.problems.iter().for_each(|p| println!("Not read    {p}"));
    let needs = |next| report.subjects().iter().any(|(.., n)| *n == next);
    if needs(Next::Record) {
        println!(
            "\nA device that is not known yet may be described somewhere else. Send a report of it \
             first; docs/hardware/reports.md\nsays how to make a recording if nothing is found."
        );
    }
}

fn wait_for_start(client: &mut Client, id: &str, name: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let device = status(client)?.devices.into_iter().find(|d| d.info.id == id);
        match device.map(|d| d.state) {
            Some(DeviceState::Active) => {
                println!("{name} is now controlled by ConjureRGB.");
                return Ok(());
            }
            Some(DeviceState::Failed { message }) => return Err(format!("{name}: {message}")),
            _ if Instant::now() > deadline => {
                return Err(format!("{name} is enabled but has not started yet"));
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn stop(paths: &Paths) -> Result<(), String> {
    match Client::connect(paths) {
        Err(e) if e.kind() == ErrorKind::NotFound => println!("The engine is not running."),
        Err(e) => return Err(format!("cannot reach the engine: {e}")),
        Ok(mut client) => {
            send(&mut client, Request::Quit)?;
            drop(client);
            let deadline = Instant::now() + Duration::from_secs(6);
            while Client::connect(paths).is_ok() {
                if Instant::now() > deadline {
                    return Err("the engine is still finishing".into());
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            println!("The engine has stopped.");
        }
    }
    Ok(())
}

fn validate(files: &[&str]) -> Result<(), String> {
    let mut bad = 0;
    for file in files {
        let checked = std::fs::read_to_string(file)
            .map_err(|e| e.to_string())
            .and_then(|s| rexf::Document::check(&s).map_err(|e| e.to_string()));
        match checked {
            Err(e) => {
                bad += 1;
                println!("{file}: {e}");
            }
            Ok((_, issues)) => {
                let errors = issues.iter().any(|i| i.severity == rexf::Severity::Error);
                bad += usize::from(errors);
                println!("{file}: {}", if errors { "invalid" } else { "valid" });
                issues.iter().for_each(|i| println!("  {i}"));
            }
        }
    }
    if bad == 0 { Ok(()) } else { Err(format!("{bad} of {} files cannot be used", files.len())) }
}

fn parse_value(kind: &ParameterKind, text: &str) -> Result<Value, String> {
    let color = |s: &str| {
        let s = s.trim();
        let s = if s.starts_with('#') { s.to_string() } else { format!("#{s}") };
        s.parse::<rexf::Color>().map_err(|e| e.to_string())
    };
    Ok(match kind {
        ParameterKind::Number { min, max, .. } => Value::Number(within(text, *min, *max)?),
        ParameterKind::Boolean { .. } => Value::Boolean(match text {
            "true" | "on" | "yes" => true,
            "false" | "off" | "no" => false,
            _ => return Err("use on or off".into()),
        }),
        ParameterKind::Choice { options, .. } => {
            if !options.iter().any(|o| o.id == text) {
                let ids: Vec<_> = options.iter().map(|o| o.id.as_str()).collect();
                return Err(format!("choose one of: {}", ids.join(", ")));
            }
            Value::Text(text.into())
        }
        ParameterKind::Color { .. } => Value::Text(color(text)?.to_string()),
        ParameterKind::Palette { min_stops, max_stops, .. }
            if picture::is_picture(Path::new(text)) =>
        {
            let pixels = picture::read(Path::new(text)).map_err(|e| format!("{text}: {e}"))?;
            let (least, most) = (min_stops.unwrap_or(1), max_stops.unwrap_or(usize::MAX));
            let colors = rgb_effects::main_colors(&pixels, least, most);
            if colors.is_empty() {
                return Err(format!("{text}: all of it is transparent"));
            }
            Value::Stops(colors.into_iter().map(rexf::Stop::from).collect())
        }
        ParameterKind::Palette { .. } => {
            let stops =
                text.split(',').map(|c| color(c).map(|color| rexf::Stop { color, at: None }));
            Value::Stops(stops.collect::<Result<_, _>>()?)
        }
    })
}

fn describe(value: &Value) -> String {
    match value {
        Value::Boolean(b) => if *b { "on" } else { "off" }.into(),
        Value::Number(n) => n.to_string(),
        Value::Text(t) => t.clone(),
        Value::Stops(stops) => {
            stops.iter().map(|s| s.color.to_string()).collect::<Vec<_>>().join(",")
        }
    }
}

fn print_json(value: &impl serde::Serialize) {
    println!("{}", serde_json::to_string_pretty(value).expect("status always serializes"));
}

fn print_status(s: &Status) {
    let l = &s.lighting;
    let active = s.devices.iter().filter(|d| d.state == DeviceState::Active).count();
    println!("Engine {} is running", s.version);
    println!("Profile     {}", s.profile);
    println!("Effect      {}{}", l.effect, if l.paused { " (paused)" } else { "" });
    let now = l.now();
    println!("Speed       {}x{}", now.speed, if now.reverse { ", reversed" } else { "" });
    println!("Brightness  {:.0}%", now.brightness * 100.0);
    println!("Devices     {active} controlled, {} found", s.devices.len());
    if !s.conflicts.is_empty() {
        println!("Conflicts   {}", s.conflicts.join(", "));
        println!(
            "            These may write to the same lights. Close them if the lights flicker."
        );
    }
    if let Some(notice) = &s.notice {
        println!("Notice      {notice}");
    }
}

fn print_devices(s: &Status) {
    if s.devices.is_empty() {
        println!("No known lighting devices were found.");
    }
    for (i, d) in s.devices.iter().enumerate() {
        let state = match &d.state {
            DeviceState::Off => "not controlled".into(),
            DeviceState::Starting => "starting".into(),
            DeviceState::Active => "controlled".into(),
            DeviceState::Asleep => "paused since sleep".into(),
            DeviceState::Disconnected => "disconnected".into(),
            DeviceState::Unsupported => "not supported".into(),
            DeviceState::Failed { message } => format!("failed: {message}"),
        };
        let leds: usize = d.info.zones.iter().map(|z| d.prefs.leds(z)).sum();
        println!("{}. {} {} - {state}", i + 1, d.info.manufacturer, d.info.name);
        println!(
            "   {}, {}, {}",
            d.info.category.label(),
            d.info.connection.label(),
            d.info.hardware_id
        );
        match &d.info.support {
            Support::Verified => {}
            Support::Experimental { note } => println!("   Experimental driver. {note}"),
            Support::Unsupported { reason } => println!("   {reason}"),
        }
        if d.info.is_supported() {
            println!(
                "   {} zones, {leds} LEDs, brightness {:.0}%",
                d.info.zones.len(),
                d.prefs.brightness * 100.0
            );
        }
        println!("   id {}", d.info.id);
    }
}

fn print_effects(effects: &[EffectEntry], status: &Status) {
    for e in effects {
        let m = &e.document.metadata;
        let mark = if e.id == status.lighting.effect { "*" } else { " " };
        let origin = if e.built_in { "" } else { " (imported)" };
        println!("{mark} {}{origin}  {}", m.name, e.id);
        if let Some(d) = &m.description {
            println!("    {d}");
        }
        for p in &e.document.parameters {
            let set = status.lighting.parameters.get(&e.id).and_then(|v| v.get(&p.id));
            let value = set.cloned().unwrap_or_else(|| p.default_value());
            let range = match &p.kind {
                ParameterKind::Number { min, max, .. } => format!("  [{min} to {max}]"),
                ParameterKind::Choice { options, .. } => {
                    let ids: Vec<_> = options.iter().map(|o| o.id.as_str()).collect();
                    format!("  [{}]", ids.join(", "))
                }
                _ => String::new(),
            };
            println!("    {} = {}{range}", p.id, describe(&value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_parsed_by_kind() {
        let palette =
            rexf::Document::from_json(include_str!("../../../assets/effects/neon-shift.rexf"))
                .unwrap();
        let kind = &palette.parameters[0].kind;
        assert_eq!(describe(&parse_value(kind, "#ff0000, 00ff00").unwrap()), "#ff0000,#00ff00");
        assert!(parse_value(kind, "red").is_err());
        assert!(within("nan", 0.0, 1.0).is_err());
    }
}
