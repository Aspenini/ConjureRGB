use super::lighting::percent;
use super::{ask, heading, lifecycle, muted, report, scroller, setting, slider, strong};
use crate::finder::Finder;
use crate::icons;
use crate::state::{Engine, State};
use crate::theme::{PAGE, stage};
use rgb_core::config::{ChannelOrder, GAMMA, ZonePrefs};
use rgb_core::ipc::{ColorTest, DeviceState, DeviceStatus, TestColor};
use rgb_core::{Support, Zone};
use rune::{Color, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, Slider, Switch};

const LIST: f32 = 332.0;
/// Size of the drawing of a device's LEDs.
pub const PICTURE: (f32, f32) = (520.0, 112.0);

pub fn view(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    confirm(s, k, layer);
    let selected = s.selected.as_ref().and_then(|id| s.device(id));
    let detail = match (&s.reporting, selected) {
        (Some(r), _) => report::view(s, k, layer, r),
        (None, Some(d)) => details(s, k, layer, d),
        (None, None) => el(),
    };
    let lower = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(40.0)
        .child(list(s, k))
        .child(scroller("details", k, detail.pb(PAGE)).grow(1.0));
    col()
        .key("devices")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAGE)
        .pt(4.0)
        .gap(20.0)
        .children(conflicts(s, k))
        .child(lower)
}

fn conflicts(s: &State, k: &Kit) -> Option<El> {
    let names = &s.status.conflicts;
    let (last, rest) = names.split_last()?;
    let who =
        if rest.is_empty() { last.clone() } else { format!("{} and {last}", rest.join(", ")) };
    let is = if rest.is_empty() { "is" } else { "are" };
    Some(
        col()
            .key("conflicts")
            .role("note")
            .w_full()
            .px(16.0)
            .py(12.0)
            .gap(2.0)
            .radius(10.0)
            .fill(k.c.warning.bg)
            .child(
                text(format!("{who} {is} running"))
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .wrap(),
            )
            .child(muted(
                k,
                "Two programs driving the same lights cause flicker. Stop the others, or turn \
                 off their control of a device, before turning that device on here.",
            )),
    )
}

fn list(s: &State, k: &Kit) -> El {
    let devices = s.sorted_devices();
    let empty = devices.is_empty().then(|| {
        muted(
            k,
            match &s.engine {
                Engine::Lost(why) => why.clone(),
                _ if s.status.scanning => "Looking for devices".into(),
                _ => "No known lighting devices were found. Plug one in, or look again.".into(),
            },
        )
    });
    let rescan = Button::new(if s.status.scanning { "Looking" } else { "Look again" })
        .variant(ButtonVariant::GhostMuted)
        .disabled(s.status.scanning || !s.is_connected())
        .on_press(|s: &mut State| s.rescan())
        .build(k);
    let content = col()
        .w_full()
        .gap(4.0)
        .pb(PAGE)
        .child(
            row()
                .w_full()
                .h(28.0)
                .pl(8.0)
                .center_y()
                .justify_between()
                .child(heading(k, "Devices"))
                .child(rescan),
        )
        .children(empty.map(|e| el().px(8.0).child(e.w(LIST - 16.0))))
        .children(devices.into_iter().map(|d| device_row(s, k, d)))
        .child(
            row().w_full().pt(12.0).pl(8.0).child(
                Button::new("Report a missing device")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(!s.is_connected())
                    .on_press(|s: &mut State| s.start_report(None))
                    .build(k)
                    .key("report-missing"),
            ),
        );
    scroller("device-list", k, content).w(LIST)
}

fn state_label(d: &DeviceStatus) -> String {
    match &d.state {
        DeviceState::Off => "Off".into(),
        DeviceState::Starting => "Starting".into(),
        DeviceState::Active => "On".into(),
        DeviceState::Asleep => "Paused since sleep".into(),
        DeviceState::Disconnected => "Disconnected".into(),
        DeviceState::Unsupported => "Not supported".into(),
        DeviceState::Failed { .. } => "Stopped by a problem".into(),
    }
}

fn device_row(s: &State, k: &Kit, d: &DeviceStatus) -> El {
    let info = &d.info;
    let on = s.reporting.is_none() && s.selected.as_ref() == Some(&info.id);
    let ink = if info.is_supported() { k.c.text_base } else { k.c.text_muted };
    let (select, toggle) = (info.id.clone(), info.id.clone());
    let switch = info.is_supported().then(|| {
        Switch::new(d.prefs.enabled)
            .key(format!("on-{}", info.id))
            .label(format!("Control {}", info.name))
            .hide_label()
            .on_toggle(move |s: &mut State| {
                s.select(&toggle);
                s.toggle_device(&toggle);
            })
            .build(k)
    });
    row()
        .key(info.id.clone())
        .role("option")
        .label(format!("{} {}, {}", info.manufacturer, info.name, state_label(d)))
        .checked(on)
        .focusable(true)
        .w_full()
        .h(60.0)
        .px(12.0)
        .gap(14.0)
        .center_y()
        .radius(12.0)
        .fill(if on { k.c.text_base.alpha(0.09) } else { Color::TRANSPARENT })
        .hover(k.c.hover)
        .press(k.c.pressed)
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .on_press(move |s: &mut State| s.select(&select))
        .child(icons::device(info, 26.0, ink))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .a11y_hidden()
                .child(text(info.name.clone()).font(k.ty.ui_medium).color(ink).truncate())
                .child(text(state_label(d)).font(k.ty.ui).color(k.c.text_muted).truncate()),
        )
        .children(switch)
}

fn details(s: &State, k: &Kit, layer: &mut Vec<El>, d: &DeviceStatus) -> El {
    let info = &d.info;
    let tools = (d.state == DeviceState::Active).then(|| {
        let (flash, test) = (info.id.clone(), info.id.clone());
        row()
            .gap(8.0)
            .child(
                Button::new("Test colors")
                    .disabled(d.testing.is_some())
                    .on_press(move |s: &mut State| s.test_colors(&test, Some(ColorTest::All)))
                    .build(k)
                    .key("test-colors"),
            )
            .child(
                Button::new("Flash to identify")
                    .on_press(move |s: &mut State| s.identify(&flash))
                    .build(k),
            )
    });
    let header = row()
        .w_full()
        .gap(16.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(
                    text(info.name.clone())
                        .role("heading")
                        .font(strong(k, 22.0))
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(
                    text(format!("{} {}", info.manufacturer, info.category.label().to_lowercase()))
                        .font(k.ty.ui)
                        .color(k.c.text_muted),
                ),
        )
        .children(tools);
    let body = col().key(format!("details-{}", info.id)).w_full().max_w(620.0).pr(4.0).gap(28.0);
    let body = body.child(header);
    let body = match (&info.support, &d.state) {
        (Support::Unsupported { reason }, _) => {
            let id = info.id.clone();
            let help = Button::new("Help to support it")
                .disabled(!s.is_connected())
                .on_press(move |s: &mut State| s.start_report(Some(&id)))
                .build(k)
                .key("report-this");
            let help = row().child(help);
            return body.child(muted(k, reason.clone())).child(help).child(facts(k, d));
        }
        (_, DeviceState::Failed { message }) => body.child(muted(
            k,
            format!("ConjureRGB stopped controlling this device: {message}. Turn it off and on to try again."),
        )),
        _ => body,
    };
    let test = d.testing.filter(|_| d.state == DeviceState::Active);
    // The drawing shows the effect, so not while something else is shown.
    let picture = (!info.zones.is_empty() && test.is_none()).then(|| {
        el().w_full()
            .h(PICTURE.1)
            .radius(12.0)
            .clip_rounded(12.0)
            .fill(stage())
            .center()
            .role("img")
            .label("Live preview of this device's lights")
            .child(el().size(PICTURE.0, PICTURE.1).live_shape(&s.preview.device))
    });
    body.children(picture)
        .children(test.map(|color| color_test(k, d, color)))
        .child(color(k, d))
        .children((!info.zones.is_empty()).then(|| zones(s, k, d)))
        .child(col().w_full().gap(12.0).child(heading(k, "Behavior")).child(lifecycle::rows(
            s,
            k,
            layer,
            Some(&info.id),
            &info.exit_actions,
        )))
        .child(facts(k, d))
}

fn color(k: &Kit, d: &DeviceStatus) -> El {
    let (id, p) = (&d.info.id, &d.prefs);
    let bind = |f: fn(&mut rgb_core::config::DevicePrefs, f64)| {
        let id = id.clone();
        move |s: &mut State, v: f32, _: bool| {
            let v = (f64::from(v) * 1000.0).round() / 1000.0;
            s.update_prefs(&id, |p| f(p, v));
        }
    };
    let unit = |key: &str, v: f64| Slider::new(key, v as f32).range(0.0..=1.0).step(0.01);
    let gamma = Slider::new("gamma", p.gamma as f32)
        .range(*GAMMA.start() as f32..=*GAMMA.end() as f32)
        .step(0.05)
        .on_change(bind(|p, v| p.gamma = v));
    let channels = row()
        .w_full()
        .gap(20.0)
        .child(
            slider(
                k,
                "red",
                "Red",
                percent(p.gain[0]),
                unit("red", p.gain[0]).on_change(bind(|p, v| p.gain[0] = v)),
                false,
            )
            .grow(1.0),
        )
        .child(
            slider(
                k,
                "green",
                "Green",
                percent(p.gain[1]),
                unit("green", p.gain[1]).on_change(bind(|p, v| p.gain[1] = v)),
                false,
            )
            .grow(1.0),
        )
        .child(
            slider(
                k,
                "blue",
                "Blue",
                percent(p.gain[2]),
                unit("blue", p.gain[2]).on_change(bind(|p, v| p.gain[2] = v)),
                false,
            )
            .grow(1.0),
        );
    let labels = ChannelOrder::ALL.map(|(_, label)| label);
    let current = ChannelOrder::ALL.iter().position(|(o, _)| *o == p.order);
    let owner = id.clone();
    let order =
        SegmentedControl::new(&labels, current).key("order").label("Channel order").fit().on_pick(
            move |s: &mut State, i, _| {
                s.update_prefs(&owner, |p| p.order = ChannelOrder::ALL[i].0);
            },
        );
    col()
        .w_full()
        .gap(18.0)
        .child(heading(k, "Color"))
        .child(slider(
            k,
            "device-brightness",
            "Brightness",
            percent(p.brightness),
            unit("device-brightness", p.brightness).on_change(bind(|p, v| p.brightness = v)),
            false,
        ))
        .child(channels)
        .child(slider(k, "gamma", "Gamma", format!("{:.2}", p.gamma), gamma, false))
        .child(setting(
            k,
            "Channel order",
            Some("Change this only if colors come out swapped."),
            order.build(k),
        ))
}

fn zones(s: &State, k: &Kit, d: &DeviceStatus) -> El {
    let rows = d.info.zones.iter().map(|z| zone(s, k, d, z));
    col().w_full().gap(12.0).child(heading(k, "Zones")).children(rows)
}

fn zone(s: &State, k: &Kit, d: &DeviceStatus, z: &Zone) -> El {
    let prefs = d.prefs.zones.get(&z.id).cloned().unwrap_or_default();
    let change = |f: fn(&mut ZonePrefs, usize)| {
        let (id, zone) = (d.info.id.clone(), z.id.clone());
        move |s: &mut State, n: usize| {
            s.update_prefs(&id, |p| f(p.zones.entry(zone.clone()).or_default(), n));
        }
    };
    let (flip, turn) =
        (change(|p, _| p.enabled = !p.enabled), change(|p, _| p.reversed = !p.reversed));
    let count = d.prefs.leds(z);
    let reverse = (count > 1).then(|| {
        Button::new(if prefs.reversed { "Reversed" } else { "Reverse" })
            .variant(if prefs.reversed {
                ButtonVariant::Neutral
            } else {
                ButtonVariant::GhostMuted
            })
            .pressed(prefs.reversed)
            .on_press(move |s: &mut State| turn(s, 0))
            .build(k)
            .label(format!("Reverse {}", z.name))
    });
    let switch = Switch::new(prefs.enabled)
        .key(format!("zone-{}", z.id))
        .label(format!("Light {}", z.name))
        .hide_label()
        .on_toggle(move |s: &mut State| flip(s, 0))
        .build(k);
    let controls = row().gap(12.0).center_y().children(reverse).child(switch);
    let note = match count {
        0 if !prefs.enabled => "Off. Turn it on to set how many LEDs are plugged in.".into(),
        0 => "Not used. Set how many LEDs are plugged in to light them.".into(),
        1 => "1 LED".into(),
        _ => format!("{count} LEDs"),
    };
    let length =
        z.resizable_to.filter(|_| prefs.enabled).map(|most| length(s, k, d, z, count, most));
    col()
        .key(format!("zone-row-{}", z.id))
        .w_full()
        .gap(8.0)
        .child(setting(k, &z.name, Some(&note), controls))
        .children(length)
}

/// The number of LEDs on a header: a slider, buttons for one more or less, and the finder.
fn length(s: &State, k: &Kit, d: &DeviceStatus, z: &Zone, count: usize, most: usize) -> El {
    let set = {
        let (id, zone) = (d.info.id.clone(), z.id.clone());
        move |s: &mut State, n: usize| s.set_leds(&id, &zone, n)
    };
    let step = |sign: &str, name: &str, to: Option<usize>| {
        let set = set.clone();
        Button::new(sign)
            .disabled(to.is_none())
            .on_press(move |s: &mut State| to.into_iter().for_each(|n| set(s, n)))
            .build(k)
            .key(format!("{name}-{}", z.id))
            .label(format!("One {name} LED on {}", z.name))
    };
    let line =
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(text("LEDs on this header").font(k.ty.ui).color(k.c.text_base).grow(1.0))
            .child(step("\u{2212}", "less", count.checked_sub(1)))
            .child(el().w(36.0).center().a11y_hidden().child(
                text(count.to_string()).font(k.ty.ui.features("'tnum' 1")).color(k.c.text_base),
            ))
            .child(step("+", "more", Some(count + 1).filter(|n| *n <= most)));
    let slider = Slider::new(format!("leds-{}", z.id), count as f32)
        .range(0.0..=most as f32)
        .step(1.0)
        .label(format!("LEDs on {}", z.name))
        .hide_label()
        .value_text(count.to_string())
        .on_change(move |s: &mut State, v, _| set(s, v.round() as usize))
        .fill()
        .build(k);
    let mine = |f: &&Finder| f.device == d.info.id && f.zone == z.id;
    let search = match s.finder.as_ref().filter(mine) {
        Some(f) => finder(k, f),
        None => {
            let (id, zone, on) = (d.info.id.clone(), z.id.clone(), d.state == DeviceState::Active);
            let start = Button::new("Find the last LED")
                .disabled(!on)
                .on_press(move |s: &mut State| s.find_leds(&id, &zone, most))
                .build(k)
                .key(format!("find-{}", z.id));
            let hint = (!on).then(|| muted(k, "Turn this device on to use it."));
            row().gap(12.0).center_y().child(start).children(hint)
        }
    };
    col().w_full().gap(8.0).child(line).child(slider).child(search)
}

/// Which plain color the device shows, and what to make of it.
fn color_test(k: &Kit, d: &DeviceStatus, color: TestColor) -> El {
    let (pick, end) = (d.info.id.clone(), d.info.id.clone());
    let labels = TestColor::ALL.map(TestColor::label);
    let current = TestColor::ALL.iter().position(|c| *c == color);
    let colors = SegmentedControl::new(&labels, current)
        .key("test-color")
        .label("Test color")
        .fit()
        .on_pick(move |s: &mut State, i, _| {
            s.test_colors(&pick, Some(ColorTest::Only(TestColor::ALL[i])));
        });
    let done = Button::new("Done")
        .on_press(move |s: &mut State| s.test_colors(&end, None))
        .build(k)
        .key("test-done");
    let what = match color {
        TestColor::Amber => {
            "This should look orange. If it looks pale or white, raise Gamma below until it does \
             not. Pick Amber here to keep it on while you do."
                .to_string()
        }
        _ => {
            let name = color.label().to_lowercase();
            format!(
                "Everything on this device should be {name}, getting a little brighter and darker. \
                 White or any other color here does not come from the effect. If the whole device \
                 shows a different plain color, change Channel order below."
            )
        }
    };
    col()
        .key("color-test")
        .role("group")
        .label("Color test")
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(12.0)
        .radius(12.0)
        .fill(k.c.text_base.alpha(0.06))
        .child(row().w_full().center_y().justify_between().child(colors.build(k)).child(done))
        .child(muted(k, what))
}

fn finder(k: &Kit, f: &Finder) -> El {
    let answer = |label: &str, key: &str, on: bool| {
        Button::new(label)
            .on_press(move |s: &mut State| s.answer_finder(on))
            .build(k)
            .key(format!("finder-{key}"))
    };
    let buttons = row()
        .gap(8.0)
        .child(answer("Yes, one is on", "yes", true))
        .child(answer("No, all are dark", "no", false))
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(State::stop_finding)
                .build(k)
                .key("finder-cancel"),
        );
    col()
        .key("finder")
        .role("group")
        .label("LED finder")
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(10.0)
        .radius(12.0)
        .fill(k.c.text_base.alpha(0.06))
        .child(text(format!("Is LED {} on?", f.led)).font(k.ty.ui_medium).color(k.c.text_base))
        .child(muted(
            k,
            "Only this LED should be lit, in white, and everything else on this device dark. If \
             several fans share this header, the same LED lights up on each. Answer yes if you \
             see it on any of them.",
        ))
        .child(buttons)
}

fn facts(k: &Kit, d: &DeviceStatus) -> El {
    let info = &d.info;
    let leds: usize = info.zones.iter().map(|z| d.prefs.leds(z)).sum();
    let mut facts = vec![
        ("Connection", info.connection.label().to_string()),
        ("Hardware ID", info.hardware_id.clone()),
    ];
    if info.is_supported() {
        facts.push(("Driver", info.driver.clone()));
        facts.push(("Lights", format!("{leds} LEDs in {} zones", info.zones.len())));
        facts.push(("Fastest update", format!("{:.0} times a second", info.max_fps)));
        facts.push(("Updates sent", d.writes.to_string()));
    }
    match &info.support {
        Support::Verified => facts.push(("Support", "Tested on this hardware".into())),
        Support::Experimental { note } => facts.push(("Support", format!("Experimental. {note}"))),
        Support::Unsupported { .. } => {}
    }
    let line = |(name, value): (&str, String)| {
        row()
            .w_full()
            .gap(16.0)
            .child(text(name.to_string()).font(k.ty.ui.lh(18.0)).color(k.c.text_muted).w(120.0))
            .child(
                text(value)
                    .font(k.ty.ui.lh(18.0))
                    .color(k.c.text_base)
                    .wrap()
                    .grow(1.0)
                    .shrink()
                    .selectable(true),
            )
    };
    col()
        .w_full()
        .gap(8.0)
        .child(heading(k, "About this device"))
        .children(facts.into_iter().map(line))
}

/// Asks before an unproven driver is used for the first time.
pub fn confirm(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let device = s.confirm.as_ref().and_then(|id| s.device(id));
    let (name, note) = match device.map(|d| (&d.info.name, &d.info.support)) {
        Some((name, Support::Experimental { note })) => (name.as_str(), note.as_str()),
        _ => ("", ""),
    };
    let conflict = match s.status.conflicts.is_empty() {
        true => String::new(),
        false => format!(" Stop {} first.", s.status.conflicts.join(" and ")),
    };
    ask(
        k,
        layer,
        "confirm-experimental",
        device.is_some(),
        &format!("Turn on {name}?"),
        format!(
            "This driver is experimental. {note} It sends lighting commands only, and none that is \
             known to save anything to the device.{conflict}"
        ),
        ("Turn on", ButtonVariant::Contrast),
        |s| s.confirm = None,
        State::accept_experimental,
    );
}
