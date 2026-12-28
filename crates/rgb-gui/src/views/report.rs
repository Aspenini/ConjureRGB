//! Putting together a hardware report, in place of a device's details.

use super::{heading, lifecycle, muted, setting, strong};
use crate::state::{Reporting, State};
use rune::{El, FileDialogOptions, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Switch, TextField};

const ADD: &str = "Add a device";
const ALL: &str = "All unsupported devices";
/// Where the steps for a recording are explained in full.
const GUIDE: &str = "https://github.com/Aspenini/ConjureRGB/blob/master/docs/hardware/reports.md";

pub fn view(s: &State, k: &Kit, layer: &mut Vec<El>, r: &Reporting) -> El {
    let body = col()
        .key("report")
        .w_full()
        .max_w(620.0)
        .pr(4.0)
        .gap(24.0)
        .child(text("Report hardware").role("heading").font(strong(k, 22.0)).color(k.c.text_base))
        .child(muted(
            k,
            "Makes a file that helps to add support for devices. It is only saved on this PC, and \
             you decide who gets it.",
        ));
    let Some(hardware) = &r.hardware else {
        return body.child(muted(k, "Looking at this PC's devices")).child(buttons(k, r));
    };

    let (chosen, others): (Vec<_>, Vec<_>) =
        hardware.subjects().into_iter().partition(|(id, ..)| r.about.iter().any(|a| a == id));
    // What each row of the menu adds.
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    let all: Vec<String> = hardware.unsupported().into_iter().map(Into::into).collect();
    if all.iter().any(|id| !r.about.contains(id)) {
        rows.push((ALL.into(), all));
    }
    rows.extend(
        others.iter().map(|(id, name, _)| (format!("{name} ({id})"), vec![id.to_string()])),
    );
    let options: Vec<&str> = rows.iter().map(|(label, _)| label.as_str()).collect();
    let picked_from = rows.clone();
    let add = lifecycle::choose(
        s,
        k,
        layer,
        "report-device".into(),
        ADD,
        &options,
        ADD,
        340.0,
        |_| {},
        move |s, picked| {
            if let Some((_, ids)) = picked_from.iter().find(|(label, _)| label == picked) {
                s.report_about(ids, true);
            }
        },
    );
    let advice = match chosen.as_slice() {
        [] => {
            "Is it not in the list? Memory and lights that are plugged into another device do not show \
             up by themselves. Describe it below, and add the device it is plugged into if you know \
             that."
        }
        [(.., next)] => next.advice(),
        _ => {
            "One report covers them all. A recording is of one device, so to add one, make a report \
             with only that device."
        }
    };
    let several = chosen.len() > 1;
    let chosen = chosen.into_iter().map(|(id, name, next)| {
        let ids = [id.to_string()];
        let remove = Button::new("Remove")
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |s: &mut State| s.report_about(&ids, false))
            .build(k)
            .key(format!("report-remove-{id}"));
        setting(k, name, Some(&format!("{id}, {}", next.label())), remove)
    });
    let question = if several {
        "Which lights do they have, and which programs control them?"
    } else {
        "Which lights does it have, and which program controls them?"
    };
    let note = TextField::new(question, &r.note)
        .placeholder("Such as: every key and a logo, with iCUE")
        .on_edit(|s: &mut State| match &mut s.reporting {
            Some(r) => &mut r.note,
            // The field is only shown while a report is made.
            None => unreachable!("no report is being made"),
        })
        .build(k);
    const ASK: &str = "Ask devices about their lights";
    let ask = Switch::new(r.ask)
        .key("report-ask")
        .label(ASK)
        .hide_label()
        .on_toggle(|s: &mut State| s.reporting.iter_mut().for_each(|r| r.ask = !r.ask))
        .build(k);
    let ask = setting(
        k,
        ASK,
        Some(
            "Only kinds of devices that are known to answer, and only questions. No light or setting \
             changes.",
        ),
        ask,
    );
    body.child(
        col()
            .w_full()
            .gap(8.0)
            .child(setting(k, "Devices", None, add))
            .children(chosen)
            .child(muted(k, advice)),
    )
    .child(col().key("report-note").w_full().child(note))
    .child(ask)
    .children(r.can_be_recorded().then(|| recording(k, r)))
    .child(buttons(k, r))
}

fn recording(k: &Kit, r: &Reporting) -> El {
    let name = r.recording.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy());
    let control = match name {
        Some(_) => Button::new("Remove")
            .variant(ButtonVariant::GhostMuted)
            .on_press(|s: &mut State| s.reporting.iter_mut().for_each(|r| r.recording = None))
            .build(k)
            .key("report-unrecord"),
        None => Button::new("Choose file").on_press(pick_recording).build(k).key("report-record"),
    };
    let note = match &name {
        Some(name) => name.to_string(),
        None => {
            "Only needed if you are asked for it. Made with Wireshark and its USBPcap part.".into()
        }
    };
    let steps = [
        "1. If the device is on here, turn it off. Quit its own software.",
        "2. In Wireshark, start recording on all USBPcap interfaces.",
        "3. Start the device's own software. Set everything to red, then green, then blue, a few \
         seconds each. Then change each part of the device by itself, and turn the lights off.",
        "4. Stop, save the file and choose it here. Write above in which order you did what.",
    ];
    let steps = steps.into_iter().map(|t| muted(k, t));
    col()
        .key("report-recording")
        .w_full()
        .gap(12.0)
        .child(heading(k, "Recording"))
        .child(setting(k, "What its own software sends", Some(&note), control))
        .child(col().w_full().gap(4.0).children(steps))
        .child(muted(k, format!("More about it: {GUIDE}")).selectable(true))
        .child(muted(
            k,
            "Type no passwords while recording. The report keeps only what concerns this device and \
             leaves out key presses, but the recording itself has everything.",
        ))
}

fn buttons(k: &Kit, r: &Reporting) -> El {
    let save = Button::new(if r.saving { "Saving" } else { "Save report" })
        .variant(ButtonVariant::Contrast)
        .disabled(!r.is_ready())
        .on_press(save)
        .build(k)
        .key("report-save");
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .on_press(|s: &mut State| s.reporting = None)
        .build(k)
        .key("report-cancel");
    let missing = (r.hardware.is_some() && r.about.is_empty() && !r.is_ready() && !r.saving)
        .then(|| muted(k, "Add a device or describe it first."));
    col()
        .w_full()
        .gap(12.0)
        .child(muted(
            k,
            "The file lists this PC's devices by model. Serial numbers are left out where they can \
             be recognized. It is plain text, so you can read it first.",
        ))
        .child(row().w_full().gap(8.0).center_y().child(save).child(cancel).children(missing))
}

fn pick_recording(_: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Choose a recording of USB traffic".into(),
        filters: vec![("Recordings".into(), vec!["pcapng".into(), "pcap".into()])],
        ..Default::default()
    };
    tx.open_file(options, |s: &mut State, answer, tx| match answer {
        Ok(Some(path)) => s.reporting.iter_mut().for_each(|r| r.recording = Some(path.clone())),
        Ok(None) => {}
        Err(e) => s.say(format!("The file dialog did not open: {e}"), true, tx),
    });
}

fn save(s: &mut State, tx: &mut Tx) {
    let Some(r) = &s.reporting else { return };
    let options = FileDialogOptions {
        title: "Save the hardware report".into(),
        file_name: Some(r.file_name()),
        filters: vec![("Hardware report".into(), vec!["json".into()])],
        ..Default::default()
    };
    tx.save_file(options, |s: &mut State, answer, tx| match answer {
        Ok(Some(path)) => s.save_report(path),
        Ok(None) => {}
        Err(e) => s.say(format!("The file dialog did not open: {e}"), true, tx),
    });
}
