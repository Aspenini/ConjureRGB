//! The "when the app quits, shuts down, sleeps" choices, for one device or for all of them.

use super::{color_button, picker, setting};
use crate::state::{ColorTarget, Moment, State};
use rgb_core::config::WakeAction;
use rgb_core::{ExitAction, ExitKind, Rgb};
use rune::{Color, El, Tx, col, row};
use rune_kit::{Kit, Select, SelectAppearance};

/// Width of the menus in rows of settings.
pub const MENU: f32 = 212.0;
const GENERAL: &str = "Same as Settings";

/// Rows for each moment. `kinds` are the actions on offer: only what the hardware can do.
pub fn rows(
    s: &State,
    k: &Kit,
    layer: &mut Vec<El>,
    device: Option<&str>,
    kinds: &[ExitKind],
) -> El {
    let moments = [
        (Moment::Exit, "When ConjureRGB quits"),
        (Moment::Shutdown, "When the PC shuts down"),
        (Moment::Sleep, "When the PC sleeps"),
    ];
    let mut rows = col().w_full().gap(10.0);
    for (moment, title) in moments {
        rows = rows.child(action(s, k, layer, device, kinds, moment, title));
    }
    rows.child(wake(s, k, layer, device))
}

/// A menu of texts. `opened` runs as it opens.
#[allow(clippy::too_many_arguments)]
pub fn choose(
    s: &State,
    k: &Kit,
    layer: &mut Vec<El>,
    key: String,
    title: &str,
    options: &[&str],
    current: &str,
    width: f32,
    opened: fn(&mut State),
    pick: impl Fn(&mut State, &str) + Clone + 'static,
) -> El {
    let toggle = key.clone();
    Select::new(key.clone(), options)
        .label(title)
        .current(Some(current))
        .appearance(SelectAppearance::Field)
        .width(width)
        .open(s.open.as_ref() == Some(&key))
        .on_toggle(move |s: &mut State| {
            s.open = if s.open.as_ref() == Some(&toggle) { None } else { Some(toggle.clone()) };
            if s.open.is_some() {
                opened(s);
            }
        })
        .on_close(|s: &mut State| s.open = None)
        .on_choose(move |s: &mut State, v: &str, _: &mut Tx| {
            s.open = None;
            pick(s, v);
        })
        .build(k, layer)
}

fn action(
    s: &State,
    k: &Kit,
    layer: &mut Vec<El>,
    device: Option<&str>,
    kinds: &[ExitKind],
    moment: Moment,
    title: &str,
) -> El {
    let current = s.action(moment, device);
    let mut options: Vec<&str> = device.map(|_| GENERAL).into_iter().collect();
    options.extend(kinds.iter().map(|k| k.label()));
    let shown = current.map_or(GENERAL, |a| a.kind().label());
    let (kinds, owner) = (kinds.to_vec(), device.map(str::to_string));
    let select = choose(
        s,
        k,
        layer,
        format!("{moment:?}-{}", device.unwrap_or("all")),
        title,
        &options,
        shown,
        MENU,
        |_| {},
        move |s, v| {
            let kind = kinds.iter().find(|k| k.label() == v);
            let action = kind.map(|kind| match kind {
                ExitKind::TurnOff => ExitAction::TurnOff,
                ExitKind::Release => ExitAction::Release,
                ExitKind::KeepLast => ExitAction::KeepLast,
                ExitKind::Rainbow => ExitAction::Rainbow,
                ExitKind::RestorePrevious => ExitAction::RestorePrevious,
                ExitKind::StaticColor => ExitAction::StaticColor { color: Rgb::WHITE },
            });
            s.color = None;
            s.set_action(moment, owner.as_deref(), action);
            if matches!(action, Some(ExitAction::StaticColor { .. })) {
                s.edit_color(ColorTarget::Lifecycle(moment, owner.clone()));
            }
        },
    );
    let target = ColorTarget::Lifecycle(moment, device.map(str::to_string));
    let color = match current {
        Some(ExitAction::StaticColor { color: c }) => {
            let ink = Color::srgb_u8(c.r, c.g, c.b);
            Some(color_button(s, k, target.clone(), ink, format!("Color: {title}")))
        }
        _ => None,
    };
    let control = row().gap(12.0).center_y().children(color).child(select);
    col()
        .w_full()
        .gap(10.0)
        .child(setting(k, title, None, control))
        .children(picker(s, k, |t| *t == target))
}

fn wake(s: &State, k: &Kit, layer: &mut Vec<El>, device: Option<&str>) -> El {
    let title = "When the PC wakes";
    let label = |a: WakeAction| match a {
        WakeAction::Resume => "Resume lighting",
        WakeAction::LeaveAlone => "Leave the lights alone",
    };
    let current = match device {
        Some(id) => s.device(id).and_then(|d| d.prefs.wake),
        None => Some(s.status.settings.lifecycle.wake),
    };
    let mut options: Vec<&str> = device.map(|_| GENERAL).into_iter().collect();
    options.extend([label(WakeAction::Resume), label(WakeAction::LeaveAlone)]);
    let owner = device.map(str::to_string);
    let select = choose(
        s,
        k,
        layer,
        format!("Wake-{}", device.unwrap_or("all")),
        title,
        &options,
        current.map_or(GENERAL, label),
        MENU,
        |_| {},
        move |s, v| {
            let picked = [WakeAction::Resume, WakeAction::LeaveAlone];
            let picked = picked.into_iter().find(|a| label(*a) == v);
            match (&owner, picked) {
                (Some(id), picked) => s.update_prefs(id, |p| p.wake = picked),
                (None, Some(picked)) => s.update_settings(|s| s.lifecycle.wake = picked),
                (None, None) => {}
            }
        },
    );
    setting(k, title, None, select)
}
