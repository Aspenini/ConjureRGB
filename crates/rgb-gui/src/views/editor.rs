//! The effect editor: the layers on the left, and what the selected one looks like on the right.
//! The preview above and the lights follow every change.

use super::lighting::{LIST, palette, percent, trim};
use super::{heading, muted, scroller, setting, slider};
use crate::editor::{self, Editor, Kind};
use crate::state::{Colors, State};
use crate::theme::{PAGE, stage};
use rexf::{Blend, Document, Easing, Layer, LayerKind, MAX_LAYERS, Number, ParameterKind, Wrap};
use rune::{Color, El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, Slider, TextField};

/// The effect's name and the buttons beside it.
pub fn title(k: &Kit, e: &Editor) -> [El; 4] {
    let name = TextField::new("Effect name", &e.name)
        .hide_label()
        .placeholder("Name")
        .on_edit(|s: &mut State| match &mut s.editor {
            Some(editor) => &mut editor.name,
            // The field is only shown while an effect is being edited.
            None => unreachable!("the editor is closed"),
        })
        .build(k);
    [
        col().key("effect-name").w(320.0).child(name),
        col()
            .grow(1.0)
            .shrink()
            .child(text("Changes are kept as you make them.").font(k.ty.ui).color(k.c.text_muted)),
        Button::new("Undo")
            .disabled(!e.can_undo())
            .on_press(|s: &mut State| s.undo())
            .build(k)
            .key("undo"),
        Button::new("Done")
            .variant(ButtonVariant::Contrast)
            .on_press(|s: &mut State| s.stop_editing())
            .build(k)
            .key("done"),
    ]
}

pub fn panels(s: &State, k: &Kit, e: &Editor) -> [El; 2] {
    let top_first = e.document.layers.iter().enumerate().rev();
    let rows = top_first.map(|(i, layer)| layer_row(k, e, i, layer));
    let full = e.document.layers.len() >= MAX_LAYERS;
    let add = Kind::ALL.map(|kind| {
        Button::new(kind.label())
            .disabled(full)
            .on_press(move |s: &mut State| add_layer(s, kind))
            .build(k)
            .key(format!("add-{kind:?}"))
    });
    let list = col()
        .w_full()
        .gap(20.0)
        .pb(PAGE)
        .child(col().w_full().gap(2.0).role("listbox").label("Layers").children(rows))
        .child(
            col()
                .px(8.0)
                .gap(10.0)
                .child(muted(k, "Add a layer on top"))
                .child(row().flex_wrap().gap(8.0).children(add)),
        );
    let selected = e.document.layers.get(e.layer);
    let whole =
        col().w_full().gap(18.0).child(heading(k, "Whole effect")).child(length(k, &e.document));
    let controls = col()
        .w_full()
        .max_w(620.0)
        .pr(4.0)
        .pb(PAGE)
        .gap(32.0)
        .children(selected.map(|layer| controls(s, k, e, layer)))
        .child(whole);
    [scroller("layers", k, list).w(LIST), scroller("layer", k, controls).grow(1.0)]
}

fn add_layer(s: &mut State, kind: Kind) {
    let Some(editor) = &s.editor else { return };
    // A layer above others starts out letting them through.
    let colors = ["#00c2ff", "#000000"].map(|c| c.parse().expect("a color"));
    let mut layer = editor::new_layer(kind, &colors);
    if !editor.document.layers.is_empty() {
        layer.blend = Blend::Screen;
    }
    let index = editor.document.layers.len();
    s.edit("add", |d| d.layers.push(layer));
    s.select_layer(index);
}

fn layer_row(k: &Kit, e: &Editor, index: usize, layer: &Layer) -> El {
    let on = index == e.layer;
    let hidden = matches!(layer.visible, Number::Constant(v) if v < 0.5);
    let picture = el()
        .size(52.0, 28.0)
        .radius(7.0)
        .clip_rounded(7.0)
        .fill(stage())
        .opacity(if hidden { 0.35 } else { 1.0 })
        .children(e.pictures.get(index).map(|p| el().w_full().h_full().radius(7.0).pixels(p)));
    let can_hide = on && matches!(layer.visible, Number::Constant(_));
    let hide = can_hide.then(|| {
        Button::new(if hidden { "Show" } else { "Hide" })
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut State| {
                let shown = Number::Constant(f64::from(u8::from(hidden)));
                s.edit("visible", |d| d.layers[index].visible = shown);
            })
            .build(k)
            .key("hide-layer")
    });
    let title = editor::title(layer).to_string();
    let ink = if hidden { k.c.text_muted } else { k.c.text_base };
    row()
        .key(format!("layer-{index}"))
        .role("option")
        .label(title.clone())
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
        .on_press(move |s: &mut State| s.select_layer(index))
        .child(picture)
        .child(
            text(title)
                .font(if on { k.ty.ui_medium } else { k.ty.ui })
                .color(ink)
                .truncate()
                .grow(1.0)
                .a11y_hidden(),
        )
        .children(hide)
}

fn length(k: &Kit, document: &Document) -> El {
    let seconds = document.duration;
    let control = Slider::new("e-length", seconds as f32)
        .range(1.0..=(seconds as f32).max(60.0))
        .step(1.0)
        .on_change(|s: &mut State, v, _| s.edit("length", |d| d.duration = f64::from(v)));
    slider(k, "length", "One loop takes", format!("{} s", trim(seconds)), control, false)
}

/// Everything about the selected layer.
fn controls(s: &State, k: &Kit, e: &Editor, layer: &Layer) -> El {
    let (document, index) = (&e.document, e.layer);
    let kind = Kind::of(layer);
    let shape = segments(k, "shape", "Shape", &Kind::ALL.map(Kind::label), {
        Kind::ALL.iter().position(|a| *a == kind)
    })
    .on_pick(move |s: &mut State, i, _| {
        s.color = None;
        s.edit("shape", |d| editor::set_kind(d, index, Kind::ALL[i]));
    });
    let mut all =
        vec![order(k, e), setting(k, "Shape", None, shape.build(k)), colors(s, k, document, index)];
    if let LayerKind::Gradient(gradient) = &layer.kind {
        if let Some(palette) = editor::layer_palette(document, layer) {
            all.extend(reading(k, index, palette));
            all.push(match editor::movement(&gradient.phase, palette.wrap) {
                Some(times) => movement(k, index, times, palette.wrap),
                None => number(k, document, index, &PHASE, &gradient.phase),
            });
        }
        if kind != Kind::Rings {
            all.push(number(k, document, index, &ANGLE, &gradient.angle));
        }
        all.push(number(k, document, index, &FREQUENCY, &gradient.frequency));
        if kind != Kind::Stripes {
            all.push(number(k, document, index, &CENTER_X, &gradient.center[0]));
            all.push(number(k, document, index, &CENTER_Y, &gradient.center[1]));
        }
    }
    match editor::pulse(&layer.opacity) {
        Some((strength, times)) => all.extend(pulse(k, index, strength, times)),
        None => all.push(number(k, document, index, &OPACITY, &layer.opacity)),
    }
    if index > 0 {
        const BLENDS: [Blend; 4] = [Blend::Normal, Blend::Add, Blend::Screen, Blend::Multiply];
        let labels = ["Cover", "Add", "Brighten", "Tint"];
        let current = BLENDS.iter().position(|b| *b == layer.blend);
        let control = segments(k, "blend", "On the layers below", &labels, current).on_pick(
            move |s: &mut State, i, _| s.edit("blend", |d| d.layers[index].blend = BLENDS[i]),
        );
        all.push(setting(k, "On the layers below", None, control.build(k)));
    }
    col().w_full().gap(18.0).children(all)
}

/// The layer's name, and its place among the others.
fn order(k: &Kit, e: &Editor) -> El {
    let (index, count) = (e.layer, e.document.layers.len());
    let button = |label: &str, off: bool, f: fn(&mut State, usize)| {
        Button::new(label)
            .variant(ButtonVariant::GhostMuted)
            .disabled(off)
            .on_press(move |s: &mut State| f(s, index))
            .build(k)
            .key(format!("layer-{}", label.to_lowercase()))
    };
    fn swap(s: &mut State, from: usize, to: usize) {
        s.edit("order", |d| d.layers.swap(from, to));
        s.select_layer(to);
    }
    row()
        .w_full()
        .h(24.0)
        .center_y()
        .child(heading(k, editor::title(&e.document.layers[index])).grow(1.0))
        .child(button("Up", index + 1 >= count, |s, i| swap(s, i, i + 1)))
        .child(button("Down", index == 0, |s, i| swap(s, i, i - 1)))
        .child(button("Duplicate", count >= MAX_LAYERS, |s, i| {
            s.edit("duplicate", |d| d.layers.insert(i + 1, d.layers[i].clone()));
            s.select_layer(i + 1);
        }))
        .child(button("Remove", count <= 1, |s, i| {
            s.edit("remove", |d| {
                d.layers.remove(i);
            });
            s.select_layer(i.saturating_sub(1));
        }))
}

fn segments(
    _: &Kit,
    key: &str,
    title: &str,
    labels: &[&str],
    current: Option<usize>,
) -> SegmentedControl {
    SegmentedControl::new(labels, current).key(format!("e-{key}")).label(title).fit()
}

fn colors(s: &State, k: &Kit, document: &Document, index: usize) -> El {
    let range = editor::stops_range(document, index);
    let title = if range.1 == 1 { "Color" } else { "Colors" };
    if editor::stops(document, index).is_none() {
        return own_way(k, title, "e-colors", move |s| {
            s.edit("colors", |d| editor::set_stops(d, index, vec![rexf::Color::BLACK.into()]));
        });
    }
    let shared = match editor::sharing(document, index) {
        0 => None,
        1 => Some("Another layer uses the same colors.".to_string()),
        n => Some(format!("{n} other layers use the same colors.")),
    };
    col()
        .w_full()
        .gap(8.0)
        .child(palette(s, k, &Colors::Layer(index), title, range))
        .children(shared.map(|t| muted(k, t)))
}

/// How the colors follow each other.
fn reading(k: &Kit, index: usize, palette: &rexf::Palette) -> [El; 2] {
    const WRAPS: [Wrap; 3] = [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp];
    let wrap = WRAPS.iter().position(|w| *w == palette.wrap);
    let labels = ["Start again", "Go back", "Stay"];
    let wrap = segments(k, "wrap", "After the last color", &labels, wrap).on_pick(
        move |s: &mut State, i, _| s.edit("wrap", |d| editor::set_wrap(d, index, WRAPS[i])),
    );
    const EDGES: [Easing; 2] = [Easing::Linear, Easing::Hold];
    let edges = EDGES.iter().position(|e| *e == palette.easing);
    let edges = segments(k, "edges", "Between colors", &["Blend", "Hard edge"], edges).on_pick(
        move |s: &mut State, i, _| {
            s.edit("edges", |d| editor::change_palette(d, index, |p| p.easing = EDGES[i]));
        },
    );
    [
        setting(k, "Between colors", None, edges.build(k)),
        setting(k, "After the last color", None, wrap.build(k)),
    ]
}

fn movement(k: &Kit, index: usize, times: i32, wrap: Wrap) -> El {
    let shown = match times {
        0 => "Still".to_string(),
        1.. => format!("{times}× a loop, forwards"),
        _ => format!("{}× a loop, backwards", -times),
    };
    let most = times.abs().max(8) as f32;
    let control = Slider::new("e-movement", times as f32).range(-most..=most).step(1.0).on_change(
        move |s: &mut State, v, _| {
            s.edit("movement", |d| {
                if let LayerKind::Gradient(g) = &mut d.layers[index].kind {
                    g.phase = editor::movement_of(v.round() as i32, editor::start(&g.phase), wrap);
                }
            });
        },
    );
    slider(k, "movement", "Movement", shown, control, false)
}

fn pulse(k: &Kit, index: usize, strength: f64, times: u32) -> [El; 2] {
    let set = move |s: &mut State, control: &str, strength: f64, times: u32| {
        s.edit(control, |d| d.layers[index].opacity = editor::pulse_of(strength, times));
    };
    let strong = Slider::new("e-strength", strength as f32)
        .range(0.0..=1.0)
        .step(0.01)
        .on_change(move |s: &mut State, v, _| set(s, "strength", tidy(v), times));
    let shown = if times == 0 { "Off".to_string() } else { format!("{times}× a loop") };
    let often = Slider::new("e-pulse", times as f32)
        .range(0.0..=times.max(12) as f32)
        .step(1.0)
        .on_change(move |s: &mut State, v, _| set(s, "pulse", strength, v.round() as u32));
    [
        slider(k, "strength", "Strength", percent(strength), strong, false),
        slider(k, "pulse", "Pulse", shown, often, false),
    ]
}

/// Undoes what rounding to 32 bits did to values such as 0.1.
fn tidy(v: f32) -> f64 {
    (f64::from(v) * 1e4).round() / 1e4
}

/// One of a layer's numbers.
struct Setting {
    key: &'static str,
    label: &'static str,
    range: (f64, f64),
    step: f64,
    shown: fn(f64) -> String,
    /// What it becomes in place of an animation.
    plain: f64,
    find: fn(&mut Layer) -> Option<&mut Number>,
}

fn gradient(layer: &mut Layer) -> Option<&mut rexf::Gradient> {
    match &mut layer.kind {
        LayerKind::Gradient(gradient) => Some(gradient),
        LayerKind::Solid { .. } => None,
    }
}

const PHASE: Setting = Setting {
    key: "phase",
    label: "Movement",
    range: (0.0, 1.0),
    step: 0.01,
    shown: percent,
    plain: 0.0,
    find: |l| gradient(l).map(|g| &mut g.phase),
};
const ANGLE: Setting = Setting {
    key: "angle",
    label: "Direction",
    range: (0.0, 360.0),
    step: 5.0,
    shown: |v| format!("{}°", trim(v)),
    plain: 0.0,
    find: |l| gradient(l).map(|g| &mut g.angle),
};
const FREQUENCY: Setting = Setting {
    key: "frequency",
    label: "Repeats",
    range: (0.25, 8.0),
    step: 0.25,
    shown: |v| format!("{}×", trim(v)),
    plain: 1.0,
    find: |l| gradient(l).map(|g| &mut g.frequency),
};
const CENTER_X: Setting = Setting {
    key: "center-x",
    label: "Center, from the left",
    range: (0.0, 1.0),
    step: 0.01,
    shown: percent,
    plain: 0.5,
    find: |l| gradient(l).map(|g| &mut g.center[0]),
};
const CENTER_Y: Setting = Setting {
    key: "center-y",
    label: "Center, from the top",
    find: |l| gradient(l).map(|g| &mut g.center[1]),
    ..CENTER_X
};
const OPACITY: Setting = Setting {
    key: "opacity",
    label: "Strength",
    plain: 1.0,
    find: |l| Some(&mut l.opacity),
    ..PHASE
};

fn number(k: &Kit, document: &Document, index: usize, about: &Setting, value: &Number) -> El {
    let Setting { key, label, range: (min, max), step, shown, plain, find } = *about;
    let set = move |s: &mut State, v: f64| {
        s.edit(key, |d| {
            if let Some(number) = find(&mut d.layers[index]) {
                *number = Number::Constant(v);
            }
        });
    };
    let parameter = match value {
        Number::Constant(v) => {
            let control = Slider::new(format!("e-{key}"), *v as f32)
                .range(min.min(*v) as f32..=max.max(*v) as f32)
                .step(step as f32)
                .on_change(move |s: &mut State, v, _| set(s, tidy(v)));
            return slider(k, key, label, shown(*v), control, false);
        }
        Number::Parameter(p) => document.parameters.iter().find(|known| known.id == p.param),
        Number::Track(_) => None,
    };
    // One of the effect's own settings, unless a reading sets it.
    if let Some(p) = parameter.filter(|p| !rgb_effects::is_live(document, &p.id))
        && let ParameterKind::Number { min, max, default, step, unit } = &p.kind
    {
        let id = p.id.clone();
        let shown = format!("{} {}", trim(*default), unit.as_deref().unwrap_or_default());
        let control = Slider::new(format!("e-{key}"), *default as f32)
            .range(*min as f32..=*max as f32)
            .step(step.unwrap_or((max - min) / 100.0) as f32)
            .on_change(move |s: &mut State, v, _| {
                s.edit(&id, |d| {
                    let own = d.parameters.iter_mut().find(|p| p.id == id).map(|p| &mut p.kind);
                    if let Some(ParameterKind::Number { default, .. }) = own {
                        *default = tidy(v);
                    }
                });
            });
        let title = format!("{label}: {}", p.label());
        return slider(k, key, &title, shown.trim().into(), control, false);
    }
    own_way(k, label, &format!("e-{key}"), move |s| set(s, plain))
}

/// Something that changes in a way the editor has no controls for.
fn own_way(k: &Kit, label: &str, key: &str, replace: impl Fn(&mut State) + 'static) -> El {
    let button = Button::new("Replace").on_press(move |s: &mut State| replace(s)).build(k);
    let note = "Changes in its own way. Replace it to set it here.";
    setting(k, label, Some(note), button.key(key.to_string()))
}
