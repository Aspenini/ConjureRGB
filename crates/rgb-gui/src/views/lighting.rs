use super::editor;
use super::lifecycle::{MENU, choose};
use super::{ask, color_button, heading, muted, picker, scroller, setting, slider, strong};
use crate::icons;
use crate::state::{ColorTarget, Colors, State};
use crate::theme::{PAGE, stage};
use rexf::{ParameterKind, Value};
use rgb_core::ipc::{EffectEntry, LightingChange};
use rgb_core::{Listen, Sense};
use rgb_platform_windows::picture::{EXTENSIONS, is_picture};
use rune::{Color, Cx, El, FileDialogOptions, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, Slider, Switch};

const STAGE_HEIGHT: f32 = 212.0;
pub const LIST: f32 = 268.0;

pub fn view(s: &State, cx: &Cx<State>, k: &Kit, layer: &mut Vec<El>) -> El {
    s.preview.set_size(cx.window_width() - PAGE * 2.0, STAGE_HEIGHT);
    let lower = row().w_full().grow(1.0).min_h(0.0).gap(40.0).children(match &s.editor {
        Some(e) => editor::panels(s, k, e),
        None => [effects(s, k), scroller("controls", k, controls(s, k, layer).pb(PAGE)).grow(1.0)],
    });
    col()
        .key("lighting")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(PAGE)
        .gap(20.0)
        .accepts_files(|p| is_effect(p) || is_picture(p))
        .on_drop_files(|s: &mut State, files, tx| {
            for file in files {
                if is_effect(file) { s.import(file, tx) } else { s.use_picture(file, None) }
            }
        })
        .on_drop_hover(|s: &mut State, over, _| s.dropping = over)
        .child(lights(s, k))
        .child(now_playing(s, k))
        .child(lower)
}

fn is_effect(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(rexf::EXTENSION))
}

/// The preview: a field of lamps over their own glow.
fn lights(s: &State, k: &Kit) -> El {
    let name = s.current().map_or("nothing", |e| &e.document.metadata.name);
    el().key("stage")
        .role("img")
        .label(format!("Live preview of {name}"))
        .w_full()
        .h(STAGE_HEIGHT)
        .radius(14.0)
        .clip_rounded(14.0)
        .fill(stage())
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels(&s.preview.glow)
                .opacity(0.3),
        )
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).live_shape(&s.preview.lamps))
        .children(s.dropping.then(|| {
            el().key("drop")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .fill(stage().alpha(0.8))
                .child(
                    text("Drop an effect to import it, or a picture to use its colors")
                        .font(strong(k, 16.0))
                        .color(Color::WHITE),
                )
        }))
}

fn now_playing(s: &State, k: &Kit) -> El {
    let paused = s.status.lighting.paused;
    let play = el()
        .key("play")
        .role("button")
        .label(if paused { "Play" } else { "Pause" })
        .focusable(true)
        .size(40.0, 40.0)
        .radius(20.0)
        .center()
        .fill(k.c.text_base)
        .hover(k.c.page.alpha(0.12))
        .press(k.c.page.alpha(0.22))
        .focus_ring(2.0, 2.0, k.c.border_focus)
        .on_press(move |s: &mut State| {
            s.change(LightingChange { paused: Some(!paused), ..Default::default() });
        })
        .child(if paused { icons::play(20.0, k.c.page) } else { icons::pause(20.0, k.c.page) });
    let bar = row().w_full().h(48.0).gap(16.0).center_y().child(play);
    if let Some(e) = &s.editor {
        return bar.children(editor::title(k, e));
    }
    let metadata = s.current().map(|e| &e.document.metadata);
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(1.0)
        .child(
            text(metadata.map_or("No effect", |m| &m.name).to_string())
                .role("heading")
                .font(strong(k, 22.0))
                .color(k.c.text_base)
                .truncate(),
        )
        .children(
            metadata
                .and_then(|m| m.description.clone())
                .map(|d| text(d).font(k.ty.ui).color(k.c.text_muted).truncate()),
        );
    let edit = if s.current().is_some_and(|e| e.built_in) { "Edit a copy" } else { "Edit" };
    let can_edit = s.is_connected() && s.current().is_some();
    bar.child(words)
        .child(
            Button::new("New")
                .disabled(!s.is_connected())
                .on_press(|s: &mut State| s.new_effect())
                .build(k)
                .key("new-effect"),
        )
        .child(
            Button::new(edit)
                .disabled(!can_edit)
                .on_press(|s: &mut State| s.edit_effect())
                .build(k)
                .key("edit-effect"),
        )
        .child(Button::new("Import").on_press(import).build(k))
        .child(Button::new("Export").disabled(s.current().is_none()).on_press(export).build(k))
}

fn filters() -> Vec<(String, Vec<String>)> {
    vec![("RGB effect".into(), vec![rexf::EXTENSION.into()])]
}

fn import(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Import an effect".into(),
        filters: filters(),
        ..Default::default()
    };
    tx.open_file(options, |s: &mut State, answer, tx| match answer {
        Ok(Some(path)) => s.import(&path, tx),
        Ok(None) => {}
        Err(e) => s.say(format!("The file dialog did not open: {e}"), true, tx),
    });
}

fn pick_picture(target: Colors, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Use the colors of a picture".into(),
        filters: vec![("Pictures".into(), EXTENSIONS.map(String::from).to_vec())],
        ..Default::default()
    };
    tx.open_file(options, move |s: &mut State, answer, tx| match answer {
        Ok(Some(path)) => s.use_picture(&path, Some(&target)),
        Ok(None) => {}
        Err(e) => s.say(format!("The file dialog did not open: {e}"), true, tx),
    });
}

fn export(s: &mut State, tx: &mut Tx) {
    let Some((name, source)) = s.export() else { return };
    let safe: String =
        name.chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { '-' }).collect();
    let options = FileDialogOptions {
        title: "Export this effect".into(),
        file_name: Some(format!("{}.{}", safe.trim(), rexf::EXTENSION)),
        filters: filters(),
        ..Default::default()
    };
    tx.save_file(options, move |s: &mut State, answer, tx| match answer {
        Ok(Some(path)) => match std::fs::write(&path, source) {
            Ok(()) => s.say("Effect exported with its current settings", false, tx),
            Err(e) => s.say(format!("The effect was not exported: {e}"), true, tx),
        },
        Ok(None) => {}
        Err(e) => s.say(format!("The file dialog did not open: {e}"), true, tx),
    });
}

fn effects(s: &State, k: &Kit) -> El {
    let rows = s.effects.iter().map(|e| effect_row(s, k, e));
    let list = col().w_full().gap(2.0).pb(PAGE).role("listbox").label("Effects").children(rows);
    scroller("effects", k, list).w(LIST)
}

fn effect_row(s: &State, k: &Kit, e: &EffectEntry) -> El {
    let on = e.id == s.status.lighting.effect;
    let picture = el()
        .size(52.0, 28.0)
        .radius(7.0)
        .clip_rounded(7.0)
        .fill(stage())
        .children(s.swatches.get(&e.id).map(|p| el().w_full().h_full().radius(7.0).pixels(p)));
    let id = e.id.clone();
    let remove = (!e.built_in && on).then(|| {
        let id = e.id.clone();
        Button::new("Delete")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut State| s.deleting = Some(id.clone()))
            .build(k)
    });
    row()
        .key(e.id.clone())
        .role("option")
        .label(e.document.metadata.name.clone())
        .checked(on)
        .focusable(true)
        .w_full()
        .h(44.0)
        .px(8.0)
        .gap(12.0)
        .center_y()
        .radius(10.0)
        .fill(if on { k.c.text_base.alpha(0.09) } else { Color::TRANSPARENT })
        .hover(k.c.hover)
        .press(k.c.pressed)
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .on_press(move |s: &mut State| {
            if s.status.lighting.effect != id {
                s.change(LightingChange { effect: Some(id.clone()), ..Default::default() });
            }
        })
        .child(picture)
        .child(
            text(e.document.metadata.name.clone())
                .font(if on { k.ty.ui_medium } else { k.ty.ui })
                .color(k.c.text_base)
                .truncate()
                .grow(1.0)
                .a11y_hidden(),
        )
        .children(remove)
}

/// Speed runs on a logarithmic slider, so half and double are equally far from normal.
const SPEED: std::ops::RangeInclusive<f32> = -3.0..=2.0;

fn controls(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let l = s.status.lighting.now();
    let brightness = Slider::new("brightness", l.brightness as f32)
        .range(0.0..=1.0)
        .step(0.01)
        .on_change(|s: &mut State, v, _| {
            s.change(LightingChange { brightness: Some(f64::from(v)), ..Default::default() });
        });
    let speed = Slider::new("speed", (l.speed as f32).log2()).range(SPEED).step(0.25).on_change(
        |s: &mut State, v, _| {
            s.change(LightingChange { speed: Some(f64::from(v).exp2()), ..Default::default() });
        },
    );
    let reverse =
        Switch::new(l.reverse).key("reverse").label("Play backwards").hide_label().on_toggle(
            |s: &mut State| {
                let reverse = Some(!s.status.lighting.now().reverse);
                s.change(LightingChange { reverse, ..Default::default() });
            },
        );
    let speed_text = format!("{}×", (l.speed * 100.0).round() / 100.0);
    let playback = col()
        .w_full()
        .gap(18.0)
        .child(slider(k, "brightness", "Brightness", percent(l.brightness), brightness, false))
        .child(slider(k, "speed", "Speed", speed_text, speed, false))
        .child(setting(k, "Play backwards", None, reverse.build(k)));

    let document = s.current().map(|e| &e.document);
    // What a reading sets is not for people to set.
    let parameters: Vec<_> = document
        .into_iter()
        .flat_map(|d| d.parameters.iter().filter(|p| !rgb_effects::is_live(d, &p.id)))
        .collect();
    let follows = following(s);
    let hears = s.senses().contains(&Sense::Sound);
    let source = hears.then(|| listen_to(s, k, layer));
    let reset = s.is_customized().then(|| {
        Button::new("Reset")
            .variant(ButtonVariant::GhostMuted)
            .on_press(|s: &mut State| s.reset_effect())
            .build(k)
            .key("reset")
    });
    let title = row()
        .w_full()
        .h(24.0)
        .center_y()
        .justify_between()
        .child(heading(k, "This effect"))
        .children(reset);
    col()
        .w_full()
        .max_w(620.0)
        .pr(4.0)
        .gap(18.0)
        .child(title)
        .children(source)
        .children(follows.map(|f| muted(k, f).key("following")))
        .children(parameters.into_iter().map(|p| parameter(s, k, p)))
        .child(playback)
}

const EVERYTHING: &str = "Everything this PC plays";

/// The choice of whose sound to follow.
fn listen_to(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let chosen = match &s.status.lighting.listen {
        Listen::App(app) => Some(app),
        Listen::Everything => None,
    };
    // The chosen app stays in the list while it is closed.
    let closed = chosen.filter(|c| !s.sound_apps.iter().any(|a| a.file == c.file));
    let apps: Vec<_> = closed.into_iter().chain(&s.sound_apps).cloned().collect();
    let mut options = vec![EVERYTHING];
    options.extend(apps.iter().map(|a| a.name.as_str()));
    let current = chosen.and_then(|c| apps.iter().find(|a| a.file == c.file));
    let current = current.map_or(EVERYTHING, |a| a.name.as_str());
    let title = "Listen to";
    let pick = {
        let apps = apps.clone();
        move |s: &mut State, name: &str| {
            let app = apps.iter().find(|a| a.name == name && name != EVERYTHING);
            let listen = app.map_or(Listen::Everything, |a| Listen::App(a.clone()));
            s.change(LightingChange { listen: Some(listen), ..Default::default() });
        }
    };
    let ask = State::find_sound_apps;
    let menu = choose(s, k, layer, "listen".into(), title, &options, current, MENU, ask, pick);
    setting(k, title, Some("Apps appear here once they have played something."), menu)
}

/// What the effect follows and how that is going, for effects that follow anything.
pub fn following(s: &State) -> Option<String> {
    let senses = s.senses();
    if senses.is_empty() {
        return None;
    }
    let live = match &s.status.live {
        Some(live) => live,
        None if s.status.lighting.paused => return Some("Paused.".into()),
        None => return Some("Turn on a device to see it move.".into()),
    };
    if let Some(problem) = &live.problem {
        return Some(problem.clone());
    }
    let about = |sense: &Sense| match sense {
        Sense::Sound => {
            let whose = match &s.status.lighting.listen {
                Listen::App(app) => format!("only to {}", app.name),
                Listen::Everything => "to what this PC plays".into(),
            };
            format!("Listening {whose}, not to a microphone. Nothing is recorded.")
        }
        Sense::Cover if live.cover.is_empty() => {
            "There is no album cover right now, so your colors are used. Not every player shares \
             its covers with Windows."
                .into()
        }
        Sense::Cover => "The colors are from the album cover of what is playing.".into(),
        Sense::Screen => "Following your main screen. Only its average colors are used, and \
                          nothing is recorded."
            .into(),
        Sense::GpuTemperature => match live.gpu_temperature {
            Some(now) => format!("The graphics card is at {now:.0} °C."),
            None => "Reading the graphics card's temperature.".into(),
        },
        Sense::CpuPower => match live.cpu_power {
            Some(now) => format!("The processor is using {now:.0} watts."),
            None => "Reading how much power the processor uses.".into(),
        },
    };
    Some(senses.iter().map(about).collect::<Vec<_>>().join(" "))
}

pub fn percent(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

fn parameter(s: &State, k: &Kit, p: &rexf::Parameter) -> El {
    let (id, label, value) = (p.id.clone(), p.label(), s.value(p));
    let control = match (&p.kind, value) {
        (ParameterKind::Number { min, max, step, unit, .. }, Value::Number(v)) => {
            let fine = step.unwrap_or((max - min) / 100.0);
            let shown = match unit.as_deref() {
                None => trim(v),
                Some("%") => format!("{}%", trim(v)),
                Some(unit) => format!("{} {unit}", trim(v)),
            };
            let control = Slider::new(format!("p-{id}"), v as f32)
                .range(*min as f32..=*max as f32)
                .step(fine as f32)
                .on_change(move |s: &mut State, v, _| {
                    // Undo what rounding to 32 bits did to values such as 0.1.
                    let v = (f64::from(v) * 1e4).round() / 1e4;
                    s.set_parameter(&id, Some(Value::Number(v)));
                });
            slider(k, &p.id, label, shown, control, false)
        }
        (ParameterKind::Boolean { .. }, Value::Boolean(on)) => {
            let control =
                Switch::new(on).key(format!("p-{id}")).label(label).hide_label().on_toggle(
                    move |s: &mut State| s.set_parameter(&id, Some(Value::Boolean(!on))),
                );
            setting(k, label, None, control.build(k))
        }
        (ParameterKind::Choice { options, .. }, Value::Text(current)) => {
            let labels: Vec<&str> =
                options.iter().map(|o| o.label.as_deref().unwrap_or(&o.id)).collect();
            let ids: Vec<String> = options.iter().map(|o| o.id.clone()).collect();
            let control = SegmentedControl::new(&labels, ids.iter().position(|o| *o == current))
                .key(format!("p-{id}"))
                .label(label)
                .fit()
                .on_pick(move |s: &mut State, i, _| {
                    s.set_parameter(&id, Some(Value::Text(ids[i].clone())));
                });
            setting(k, label, None, control.build(k))
        }
        (ParameterKind::Color { .. }, _) => palette(s, k, &Colors::Parameter(id), label, (1, 1)),
        (ParameterKind::Palette { min_stops, max_stops, .. }, _) => {
            let count = (min_stops.unwrap_or(1), max_stops.unwrap_or(16).min(16));
            palette(s, k, &Colors::Parameter(id), label, count)
        }
        _ => el(),
    };
    match &p.description {
        Some(d) => col().w_full().gap(4.0).child(control).child(muted(k, d.clone())),
        None => control,
    }
    .key(format!("parameter-{}", p.id))
}

pub fn trim(v: f64) -> String {
    ((v * 100.0).round() / 100.0).to_string()
}

/// A row of colours, and the picker for the one that is open.
pub fn palette(s: &State, k: &Kit, of: &Colors, label: &str, (min, max): (usize, usize)) -> El {
    let stops = s.stops(of);
    let count = stops.len();
    let dots = stops.iter().enumerate().map(|(i, stop)| {
        let [r, g, b] = stop.color.to_rgb8();
        let name = if count == 1 { label.to_string() } else { format!("Color {}", i + 1) };
        let target = ColorTarget::Stop(of.clone(), i);
        color_button(s, k, target, Color::srgb_u8(r, g, b), name)
    });
    let open = match s.color.as_ref().map(|c| &c.target) {
        Some(ColorTarget::Stop(open, i)) if open == of => Some(*i),
        _ => None,
    };
    let tools = open.filter(|_| max > 1).map(|i| {
        let button = |label: &str, off: bool, f: fn(&mut State, &Colors, usize)| {
            let of = of.clone();
            Button::new(label).disabled(off).on_press(move |s: &mut State| f(s, &of, i)).build(k)
        };
        col()
            .gap(6.0)
            .child(button("Add after", count >= max, |s, of, i| s.insert_stop(of, i)))
            .child(button("Move left", i == 0, |s, of, i| s.move_stop(of, i, i - 1)))
            .child(button("Move right", i + 1 >= count, |s, of, i| s.move_stop(of, i, i + 1)))
            .child(button("Remove", count <= min, |s, of, i| s.remove_stop(of, i)))
    });
    let editor = picker(s, k, |t| matches!(t, ColorTarget::Stop(open, _) if open == of))
        .map(|e| row().pt(10.0).gap(20.0).child(e).children(tools));
    let from_picture = (max > 1).then(|| {
        let of = of.clone();
        Button::new("From a picture")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |_: &mut State, tx: &mut Tx| pick_picture(of.clone(), tx))
            .build(k)
            .key("from-picture")
    });
    let title = row()
        .w_full()
        .h(24.0)
        .center_y()
        .justify_between()
        .child(text(label.to_string()).font(k.ty.ui).color(k.c.text_base))
        .children(from_picture);
    col()
        .w_full()
        .gap(10.0)
        .child(title)
        .child(row().flex_wrap().gap(10.0).children(dots))
        .children(editor)
}

pub fn confirm_delete(s: &State, k: &Kit, layer: &mut Vec<El>) {
    let effect = s.deleting.as_ref().and_then(|id| s.effect(id));
    let name = effect.map(|e| e.document.metadata.name.as_str()).unwrap_or_default();
    ask(
        k,
        layer,
        "delete-effect",
        effect.is_some(),
        &format!("Delete {name}?"),
        "The imported copy is removed. The file you imported it from is not touched.".into(),
        ("Delete", ButtonVariant::Danger),
        |s| s.deleting = None,
        |s| {
            if let Some(id) = s.deleting.clone() {
                s.delete_effect(&id);
            }
        },
    );
}
