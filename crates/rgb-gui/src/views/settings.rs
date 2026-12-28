use super::{ask, heading, lifecycle, muted, scroller, setting, slider};
use crate::state::{Naming, State, Update, apply_appearance};
use crate::theme::PAGE;
use rgb_core::config::{Appearance, FPS, Settings};
use rgb_core::{ExitKind, LogLevel};
use rune::{El, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, Slider, Switch, TextField};

pub fn view(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let v = &s.status.settings;
    let appearance = [Appearance::System, Appearance::Light, Appearance::Dark];
    let look = SegmentedControl::new(
        &["System", "Light", "Dark"],
        appearance.iter().position(|a| *a == v.appearance),
    )
    .key("appearance")
    .label("Appearance")
    .fit()
    .on_pick(move |s: &mut State, i, tx| {
        s.update_settings(|v| v.appearance = appearance[i]);
        apply_appearance(appearance[i], tx);
    });
    let toggle = |key: &str, label: &str, on: bool, f: fn(&mut Settings)| {
        Switch::new(on)
            .key(key)
            .label(label)
            .hide_label()
            .on_toggle(move |s: &mut State| s.update_settings(f))
            .build(k)
    };
    const AURA: &str = "Close ASUS's lighting service";
    let aura = (s.status.aura || v.close_aura).then(|| {
        let switch = Switch::new(v.close_aura)
            .key("aura")
            .label(AURA)
            .hide_label()
            .disabled(s.asking_aura || !s.is_connected())
            .on_toggle(|s: &mut State| s.toggle_close_aura())
            .build(k);
        let note = "Closes it whenever it runs while a device is on here, and tells you. Fan \
                    control is not touched. Windows asks for permission when you change this.";
        setting(k, AURA, Some(note), switch)
    });
    let rate = Slider::new("fps", v.fps as f32)
        .range(*FPS.start() as f32..=*FPS.end() as f32)
        .step(5.0)
        .on_change(|s: &mut State, fps, _| s.update_settings(|v| v.fps = fps.round() as u32));
    let running = col()
        .w_full()
        .gap(14.0)
        .child(heading(k, "Running"))
        .child(setting(
            k,
            "Keep lighting on when this window closes",
            Some("The engine stays in the notification area. Quit it from there."),
            toggle("background", "Keep lighting on when this window closes", v.background, |v| {
                v.background = !v.background;
            }),
        ))
        .child(setting(
            k,
            "Start when you sign in",
            None,
            toggle("login", "Start when you sign in", v.start_at_login, |v| {
                v.start_at_login = !v.start_at_login;
            }),
        ))
        .children(aura)
        .child(slider(k, "fps", "Update rate", format!("{} per second", v.fps), rate, false))
        .child(muted(k, "Devices that need a slower rate are never sent more than they can take."));

    // Only what some device here can do is offered; every driver can keep the last color.
    let all = [
        ExitKind::KeepLast,
        ExitKind::TurnOff,
        ExitKind::Release,
        ExitKind::StaticColor,
        ExitKind::RestorePrevious,
    ];
    let devices = || s.status.devices.iter().filter(|d| d.info.is_supported());
    let lifecycle = &v.lifecycle;
    let chosen = [lifecycle.exit, lifecycle.shutdown, lifecycle.sleep];
    let offered: Vec<ExitKind> = all
        .into_iter()
        .filter(|kind| {
            *kind == ExitKind::KeepLast
                || chosen.iter().any(|a| a.kind() == *kind)
                || devices().any(|d| d.info.exit_actions.contains(kind))
        })
        .collect();
    let behavior = col()
        .w_full()
        .gap(14.0)
        .child(heading(k, "When lighting stops"))
        .child(lifecycle::rows(s, k, layer, None, &offered))
        .child(muted(
            k,
            "A device that cannot do what you pick keeps its last color. If the engine crashes or \
             is ended from Task Manager, nothing here can run.",
        ));

    let status = match &s.update {
        Update::Unknown => None,
        Update::Checking => Some("Looking for a newer version".to_string()),
        Update::None => Some("This is the newest version.".into()),
        Update::Found(r) if s.installed => Some(format!("Version {} is there.", r.version)),
        Update::Found(r) => Some(format!(
            "Version {} is there. This copy was not installed, so download it yourself.",
            r.version
        )),
        Update::Loading(r, percent) => Some(format!("Downloading {}, {percent}%", r.version)),
    };
    let button = match &s.update {
        Update::Found(_) => {
            let label = if s.installed { "Update" } else { "Open download page" };
            Button::new(label)
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State, tx: &mut Tx| s.offer_update(tx))
        }
        _ => Button::new("Check now")
            .disabled(matches!(s.update, Update::Checking | Update::Loading(..)))
            .on_press(|s: &mut State| s.check_update(true)),
    };
    const CHECK: &str = "Look for updates when this window opens";
    let updates = col()
        .w_full()
        .gap(14.0)
        .child(heading(k, "Updates"))
        .child(setting(
            k,
            &format!("ConjureRGB {}", env!("CARGO_PKG_VERSION")),
            status.as_deref(),
            button.build(k).key("update-check"),
        ))
        .child(setting(
            k,
            CHECK,
            Some(
                "Asks GitHub for the newest version. ConjureRGB uses the internet for nothing \
                 else, and installs nothing before you say so.",
            ),
            toggle("check-updates", CHECK, v.check_updates, |v| {
                v.check_updates = !v.check_updates;
            }),
        ));

    let levels = [LogLevel::Off, LogLevel::Normal, LogLevel::Detailed];
    let log = SegmentedControl::new(
        &["Off", "Normal", "Detailed"],
        levels.iter().position(|l| *l == v.log_level),
    )
    .key("log")
    .label("Log")
    .fit()
    .on_pick(move |s: &mut State, i, _| s.update_settings(|v| v.log_level = levels[i]));
    let copy = Button::new("Copy report")
        .disabled(!s.is_connected())
        .on_press(|s: &mut State| s.copy_report())
        .build(k);
    let quit = Button::new("Quit engine")
        .variant(ButtonVariant::Neutral)
        .disabled(!s.is_connected())
        .on_press(|s: &mut State| s.quit_engine())
        .build(k);
    let help = col()
        .w_full()
        .gap(14.0)
        .child(heading(k, "Troubleshooting"))
        .child(setting(k, "Log", Some("Kept on this PC only."), log.build(k)))
        .child(setting(
            k,
            "Diagnostic report",
            Some("Devices, drivers and settings, without serial numbers."),
            copy,
        ))
        .child(setting(
            k,
            &format!("Engine {}", s.status.version),
            Some("Quitting the engine stops all lighting control."),
            quit,
        ));

    let content = col()
        .w_full()
        .max_w(620.0)
        .pb(PAGE)
        .pr(4.0)
        .gap(32.0)
        .child(setting(k, "Appearance", None, look.build(k)))
        .child(profiles(s, k))
        .child(running)
        .child(behavior)
        .child(updates)
        .child(help);
    scroller("settings", k, row().w_full().justify_center().child(content))
        .w_full()
        .grow(1.0)
        .px(PAGE)
        .pt(12.0)
}

fn profiles(s: &State, k: &Kit) -> El {
    let button = |label: &str, key: String, f: Box<dyn Fn(&mut State)>| {
        Button::new(label)
            .variant(ButtonVariant::GhostMuted)
            .disabled(!s.is_connected())
            .on_press(move |s: &mut State| f(s))
            .build(k)
            .key(key)
    };
    let naming = |rename: bool| s.naming.as_ref().filter(|n| n.rename == rename);
    let rows = s.status.profiles.iter().map(|name| {
        if *name == s.status.profile {
            if let Some(n) = naming(true) {
                return name_field(k, n, "Rename");
            }
            let rename = button("Rename", "rename-profile".into(), Box::new(|s| s.ask_name(true)));
            return setting(k, name, Some("In use"), rename);
        }
        let (used, deleted) = (name.clone(), name.clone());
        let choices = row()
            .gap(4.0)
            .child(button(
                "Delete",
                format!("delete-profile-{name}"),
                Box::new(move |s| s.deleting_profile = Some(deleted.clone())),
            ))
            .child(button(
                "Use",
                format!("use-profile-{name}"),
                Box::new(move |s| s.use_profile(&used)),
            ));
        setting(k, name, None, choices)
    });
    let add = match naming(false) {
        Some(n) => name_field(k, n, "Create"),
        None => row().child(
            Button::new("New profile")
                .disabled(!s.is_connected())
                .on_press(|s: &mut State| s.ask_name(false))
                .build(k)
                .key("new-profile"),
        ),
    };
    col()
        .w_full()
        .gap(14.0)
        .child(heading(k, "Profiles"))
        .child(muted(
            k,
            "A profile holds the effects with their colors, speed and brightness, and which \
             devices are on and how bright. Changes go into the one in use. A new profile starts \
             as a copy of it.",
        ))
        .children(rows)
        .child(add)
}

fn name_field(k: &Kit, naming: &Naming, action: &str) -> El {
    let field = TextField::new("Profile name", &naming.text)
        .hide_label()
        .placeholder("Name, such as Night")
        .on_edit(|s: &mut State| match &mut s.naming {
            Some(naming) => &mut naming.text,
            // The field is only shown while a name is being typed.
            None => unreachable!("no name is being typed"),
        })
        .on_submit(|s: &mut State, _| s.save_name())
        .build(k);
    let empty = naming.text.text.trim().is_empty();
    row()
        .key("profile-name")
        .w_full()
        .gap(8.0)
        .center_y()
        .child(col().grow(1.0).shrink().child(field))
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut State| s.naming = None)
                .build(k),
        )
        .child(
            Button::new(action)
                .variant(ButtonVariant::Contrast)
                .disabled(empty)
                .on_press(State::save_name)
                .build(k)
                .key("save-profile"),
        )
}

pub fn confirm_update(s: &State, k: &Kit, layer: &mut Vec<El>) {
    const MOST: usize = 500;
    let Update::Found(release) = &s.update else { return };
    let mut notes: String = release.notes.chars().take(MOST).collect();
    if notes.len() < release.notes.len() {
        notes.push_str("...");
    }
    let gap = if notes.is_empty() { "" } else { "\n\n" };
    ask(
        k,
        layer,
        "confirm-update",
        s.confirm_update,
        &format!("Update to ConjureRGB {}?", release.version),
        format!(
            "{notes}{gap}ConjureRGB closes, updates and opens again. The lights stop following \
             effects for a moment. Your settings stay."
        ),
        ("Update", ButtonVariant::Contrast),
        |s| s.confirm_update = false,
        State::install_update,
    );
}

pub fn confirm_delete(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let name = s.deleting_profile.as_deref().unwrap_or("");
    ask(
        k,
        layer,
        "confirm-delete-profile",
        s.deleting_profile.is_some(),
        &format!("Delete the profile {name}?"),
        "Its effect settings and its choice of devices are removed from this PC.".into(),
        ("Delete", ButtonVariant::Danger),
        |s| s.deleting_profile = None,
        State::delete_profile,
    );
}
