//! The window. Each page builds its own content; what they share is here.

pub mod devices;
pub mod editor;
pub mod lifecycle;
pub mod lighting;
pub mod report;
pub mod settings;

use crate::state::{ColorTarget, Engine, Page, State, Update};
use crate::theme::{self, PAGE, TITLEBAR};
use rune::{Color, Cx, El, ScrollSpec, TextStyle, Transition, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ColorPicker, Dialog, Kit, Slider};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let k = theme::kit(cx.system_dark());
    let mut layer = Vec::new();
    let page = match s.page {
        Page::Lighting => lighting::view(s, cx, &k, &mut layer),
        Page::Devices => devices::view(s, &k, &mut layer),
        Page::Settings => settings::view(s, &k, &mut layer),
    };
    if s.page != Page::Devices {
        devices::confirm(s, &k, &mut layer);
    }
    lighting::confirm_delete(s, &k, &mut layer);
    settings::confirm_delete(s, &k, &mut layer);
    settings::confirm_update(s, &k, &mut layer);
    let body = col()
        .w_full()
        .h_full()
        .fill(k.c.page)
        .child(titlebar(s, cx, &k, &mut layer))
        .child(page)
        .children(notice(s, &k));
    rune_kit::root(body, layer)
}

fn titlebar(s: &State, cx: &Cx<State>, k: &Kit, layer: &mut Vec<El>) -> El {
    let insets = cx.chrome_insets();
    let tab = |page: Page, label: &'static str| {
        let on = s.page == page;
        el().key(label)
            .role("tab")
            .label(label)
            .checked(on)
            .focusable(true)
            .h(30.0)
            .px(12.0)
            .center()
            .radius(8.0)
            .fill(if on { k.c.text_base.alpha(0.09) } else { Color::TRANSPARENT })
            .hover(k.c.hover)
            .press(k.c.pressed)
            .focus_ring(2.0, 1.0, k.c.border_focus)
            .on_press(move |s: &mut State| s.go(page))
            .child(
                text(label)
                    .font(k.ty.ui_medium)
                    .color(if on { k.c.text_base } else { k.c.text_muted })
                    .a11y_hidden(),
            )
    };
    row()
        .key("titlebar")
        .h(TITLEBAR)
        .w_full()
        .pl(insets.leading.max(PAGE))
        .pr(insets.trailing + 16.0)
        .center_y()
        .gap(20.0)
        .window_drag()
        .child(text("ConjureRGB").font(strong(k, 14.0)).color(k.c.text_base))
        .child(
            row()
                .role("tablist")
                .label("Sections")
                .gap(2.0)
                .child(tab(Page::Lighting, "Lighting"))
                .child(tab(Page::Devices, "Devices"))
                .child(tab(Page::Settings, "Settings")),
        )
        .child(el().grow(1.0))
        .children(update(s, k))
        .child(engine_state(s, k))
        .children(profile(s, k, layer))
}

/// A newer version, once one was found.
fn update(s: &State, k: &Kit) -> Option<El> {
    match &s.update {
        Update::Found(release) => Some(
            Button::new(format!("Update to {}", release.version))
                .on_press(|s: &mut State, tx: &mut Tx| s.offer_update(tx))
                .build(k)
                .key("update"),
        ),
        Update::Loading(_, percent) => {
            Some(muted(k, format!("Downloading the update, {percent}%")).key("update-progress"))
        }
        _ => None,
    }
}

/// Switches profiles, once there is more than one.
fn profile(s: &State, k: &Kit, layer: &mut Vec<El>) -> Option<El> {
    let names: Vec<&str> = s.status.profiles.iter().map(String::as_str).collect();
    (names.len() > 1 && s.is_connected()).then(|| {
        lifecycle::choose(
            s,
            k,
            layer,
            "profile".into(),
            "Profile",
            &names,
            &s.status.profile,
            168.0,
            |_| {},
            State::use_profile,
        )
    })
}

fn engine_state(s: &State, k: &Kit) -> El {
    let quiet = |t: String| text(t).font(k.ty.ui).color(k.c.text_muted).key("engine-state");
    match &s.engine {
        Engine::Connecting => quiet("Connecting to the engine".into()),
        Engine::Lost(_) => {
            row().gap(10.0).center_y().child(quiet("Engine not running".into())).child(
                Button::new("Start engine").on_press(|s: &mut State| s.start_engine()).build(k),
            )
        }
        Engine::Connected => {
            let active = s.status.devices.iter().filter(|d| d.prefs.enabled).count();
            quiet(match active {
                0 => "No devices on".into(),
                1 => "1 device on".into(),
                n => format!("{n} devices on"),
            })
        }
    }
}

fn notice(s: &State, k: &Kit) -> Option<El> {
    s.notice.as_ref().map(|n| {
        row()
            .key("notice")
            .role(if n.bad { "alert" } else { "status" })
            .pin(None, None, Some(PAGE), Some(PAGE))
            .max_w(460.0)
            .px(16.0)
            .py(12.0)
            .gap(14.0)
            .center_y()
            .radius(10.0)
            .fill(k.c.bg_inverse)
            .shadow(6.0, 24.0, Color::BLACK.alpha(0.28))
            .transition(Transition::opacity())
            .child(text(n.text.clone()).font(k.ty.ui).color(k.c.text_inverse).wrap().shrink())
            .child(
                el().key("dismiss")
                    .role("button")
                    .label("Dismiss")
                    .focusable(true)
                    .on_press(|s: &mut State| s.notice = None)
                    .child(
                        text("Dismiss")
                            .font(k.ty.ui_medium)
                            .color(k.c.text_inverse.alpha(0.7))
                            .a11y_hidden(),
                    ),
            )
    })
}

pub fn strong(k: &Kit, size: f32) -> TextStyle {
    TextStyle { size, weight: 600.0, tracking: -0.01 * size, ..k.ty.ui_medium }.lh(size * 1.3)
}

pub fn heading(k: &Kit, title: &str) -> El {
    text(title.to_string()).role("heading").font(strong(k, 15.0)).color(k.c.text_base)
}

pub fn muted(k: &Kit, t: impl Into<String>) -> El {
    text(t.into()).font(k.ty.ui.lh(18.0)).color(k.c.text_muted).wrap()
}

/// A vertical scroll area that fills the space it is given.
pub fn scroller(key: &'static str, k: &Kit, content: El) -> El {
    let _ = k;
    col().key(key).h_full().min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(content)
}

/// A control with its name on the left and an explanation underneath.
pub fn setting(k: &Kit, title: &str, note: Option<&str>, control: El) -> El {
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .child(text(title.to_string()).font(k.ty.ui).color(k.c.text_base))
        .children(note.map(|n| muted(k, n)));
    row().w_full().gap(24.0).center_y().min_h(32.0).child(words).child(control)
}

/// A slider under its name and value.
pub fn slider(
    k: &Kit,
    key: &str,
    label: &str,
    shown: String,
    slider: Slider,
    disabled: bool,
) -> El {
    let ink = if disabled { k.c.text_faint } else { k.c.text_base };
    col()
        .key(format!("{key}-row"))
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(text(label.to_string()).font(k.ty.ui).color(ink))
                .child(
                    text(shown.clone())
                        .font(k.ty.ui.features("'tnum' 1"))
                        .color(k.c.text_muted)
                        .a11y_hidden(),
                ),
        )
        .child(
            slider.label(label).hide_label().value_text(shown).disabled(disabled).fill().build(k),
        )
}

/// A round colour that opens the picker for `target` when pressed.
pub fn color_button(s: &State, k: &Kit, target: ColorTarget, color: Color, label: String) -> El {
    let open = s.color.as_ref().is_some_and(|c| c.target == target);
    el().key(label.clone())
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .size(30.0, 30.0)
        .radius(15.0)
        .fill(color)
        .border(1.0, k.c.text_base.alpha(0.18))
        .outline(2.0, 2.0, if open { k.c.text_base } else { Color::TRANSPARENT })
        .focus_ring(2.0, 2.0, k.c.border_focus)
        .on_press(move |s: &mut State| s.toggle_color(target.clone()))
}

/// The open colour picker, if it is for a colour `wanted` accepts.
pub fn picker(s: &State, k: &Kit, wanted: impl Fn(&ColorTarget) -> bool) -> Option<El> {
    let edit = s.color.as_ref().filter(|c| wanted(&c.target))?;
    let picker = ColorPicker::new(edit.hsv)
        .label("Color")
        .size(260.0, 140.0)
        .on_change(|s: &mut State, hsv, _: &mut Tx| s.pick(hsv))
        .hex_field(&edit.hex, |s: &mut State| match &mut s.color {
            Some(edit) => &mut edit.hex,
            // The field is only shown while a colour is being edited.
            None => unreachable!("the picker is closed"),
        });
    Some(el().key("picker").child(picker.build(k)))
}

/// A question with a cancel button and one other.
#[allow(clippy::too_many_arguments)]
pub fn ask(
    k: &Kit,
    layer: &mut Vec<El>,
    key: &str,
    open: bool,
    title: &str,
    body: String,
    action: (&str, ButtonVariant),
    cancel: fn(&mut State),
    accept: fn(&mut State),
) {
    let buttons = row()
        .w_full()
        .px(16.0)
        .pt(4.0)
        .pb(16.0)
        .gap(8.0)
        .justify_end()
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(cancel).build(k))
        .child(Button::new(action.0).variant(action.1).on_press(accept).build(k));
    Dialog::new(key, title)
        .description(body)
        .width(440.0)
        .fit()
        .open(open)
        .on_close(cancel)
        .child(buttons)
        .build(k, layer);
}
