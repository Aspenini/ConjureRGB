use super::{heading, lifecycle, muted, scroller, setting, slider};
use crate::state::{State, apply_appearance};
use crate::theme::PAGE;
use rgb_core::config::{Appearance, FPS, Settings};
use rgb_core::{ExitKind, LogLevel};
use rune::{El, col, row};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, Slider, Switch};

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
            &format!("ConjureRGB {}", s.status.version),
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
        .child(running)
        .child(behavior)
        .child(help);
    scroller("settings", k, row().w_full().justify_center().child(content))
        .w_full()
        .grow(1.0)
        .px(PAGE)
        .pt(12.0)
}
