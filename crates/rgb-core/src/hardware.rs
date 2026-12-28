//! A hardware report: what a driver author needs to know about devices this program cannot drive.
//!
//! `docs/hardware/reports.md` explains each part and how a driver is made from it. Numbers that
//! documentation writes in hexadecimal are strings here, so that the file reads like it.

use serde::{Deserialize, Serialize};

pub const KIND: &str = "conjure-hardware";
/// Raised when a part changes its meaning. New parts do not raise it.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Hardware {
    /// Always [`KIND`].
    pub kind: String,
    pub version: u32,
    /// The version of this program.
    pub app: String,
    /// The Windows build.
    pub windows: String,
    /// The USB devices and graphics cards the report is about, by their ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<String>,
    /// What the user wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub board: Board,
    /// Other lighting software that is running.
    pub software: Vec<String>,
    pub usb: Vec<UsbDevice>,
    pub graphics: Vec<Graphics>,
    /// What could not be read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<Recording>,
}

/// The mainboard and PC, as the firmware names them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Board {
    pub maker: String,
    pub name: String,
    pub version: String,
    pub firmware: String,
    pub pc_maker: String,
    pub pc_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsbDevice {
    /// `046D:C08B`, vendor and product.
    pub id: String,
    pub revision: String,
    /// What the device calls itself.
    pub name: String,
    /// The name of its entry in the registry, which may be there only to say it is not supported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    pub next: Next,
    pub interfaces: Vec<UsbInterface>,
    /// Its HID collections.
    pub collections: Vec<Collection>,
    /// What it answered when it was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<Asked>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsbInterface {
    /// `None` for a device that has only one.
    pub number: Option<u8>,
    pub name: String,
    /// The driver Windows uses, such as `HidUsb` or `WinUSB`.
    pub driver: String,
    /// Class, subclass and protocol: `03/00/00`.
    pub usb_class: String,
}

/// One top-level HID collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub interface: Option<u8>,
    pub usage_page: String,
    pub usage: String,
    /// Report lengths in bytes, with the id.
    pub input: u16,
    pub output: u16,
    pub feature: u16,
    pub fields: Vec<Field>,
}

impl Collection {
    /// Whether its meaning is up to the maker, as it is for nearly all lighting. Keys and mouse
    /// movement are in other collections.
    pub fn is_vendor(&self) -> bool {
        self.usage_page.starts_with("FF")
    }
}

/// Values of one kind in a report, in the order of the report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub direction: Direction,
    /// The report's id; `00` if the collection's reports have none.
    pub report: String,
    pub usage_page: String,
    /// `0001`, or `0001-0040` for a range.
    pub usage: String,
    pub bits: u16,
    pub count: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    Input,
    Output,
    Feature,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Graphics {
    /// `10DE:2B85 1462:5303`, the card's four PCI identifiers.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    pub next: Next,
}

/// What is missing before a device can be driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Next {
    /// Nothing: there is a driver for it.
    Works,
    /// Its protocol is published, and the report has what differs between models.
    Known,
    /// It can say itself whether its protocol is a known one.
    Ask,
    /// Its protocol is not known here. If it is described nowhere else either, it has to be learned
    /// from what the device's own software sends.
    Record,
    /// It is not on USB, so only its identifiers can be compared with published ones.
    LookUp,
    /// Nothing about it suggests lights that can be controlled.
    Unlikely,
}

impl Next {
    pub fn label(self) -> &'static str {
        match self {
            Next::Works => "supported",
            Next::Known => "known protocol",
            Next::Ask => "can be asked",
            Next::Record => "not known yet",
            Next::LookUp => "identifiers only",
            Next::Unlikely => "no sign of lighting",
        }
    }

    /// What the user can do, in a sentence or two.
    pub fn advice(self) -> &'static str {
        match self {
            Next::Works => "There is already a driver for this device.",
            Next::Known => {
                "The way this device is controlled is known. The report should have what a driver \
                 needs, without a recording."
            }
            Next::Ask => {
                "This device can tell what kind of lights it has. Leave asking turned on; a \
                 recording is probably not needed."
            }
            Next::Record => {
                "ConjureRGB does not know yet how this device is controlled, but somebody else may \
                 have described it. Send the report as it is first. A recording is only needed if \
                 nothing is found."
            }
            Next::LookUp => {
                "Graphics cards cannot be recorded. The report has the numbers that tell the exact \
                 card, and it can be supported if its protocol is published somewhere."
            }
            Next::Unlikely => {
                "Nothing about this device suggests lights that a program can control."
            }
        }
    }
}

/// Questions a device was asked. None of them changes anything.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Asked {
    pub protocol: String,
    /// Whether the answers name lights that a known protocol controls.
    pub lights: bool,
    pub exchanges: Vec<Exchange>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exchange {
    /// The question, with what the answer means where that is known.
    pub what: String,
    /// Both in hexadecimal, without the zeros at the end.
    pub sent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// What a device's own software and the device said to each other.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Recording {
    pub device: String,
    pub seconds: f64,
    /// How to read `transfers`.
    pub columns: String,
    pub transfers: Vec<String>,
    /// Transfers like many others in the same few seconds, as while an effect moves.
    pub thinned: u32,
    /// Input that may be key presses or the like. It is never kept.
    pub private: u32,
    /// Whether the recording was longer than what is kept.
    pub cut: bool,
}

impl Hardware {
    pub fn device(&self, id: &str) -> Option<&UsbDevice> {
        self.usb.iter().find(|d| d.id == id)
    }

    /// What a report could be about: id, name and what is missing. Those most in need of one come
    /// first.
    pub fn subjects(&self) -> Vec<(&str, &str, Next)> {
        let usb = self.usb.iter().map(|d| {
            let name = d.entry.as_ref().or(Some(&d.name)).filter(|n| !n.is_empty());
            (d.id.as_str(), name.map_or("Unnamed device", |n| n.as_str()), d.next)
        });
        let cards = self.graphics.iter().map(|g| (g.id.as_str(), g.name.as_str(), g.next));
        let mut all: Vec<_> = usb.chain(cards).collect();
        all.sort_by_key(|(_, _, next)| match next {
            Next::Known | Next::Ask | Next::Record | Next::LookUp => 0,
            Next::Works => 1,
            Next::Unlikely => 2,
        });
        all
    }

    /// Ids of the devices that may have lights and have no driver.
    pub fn unsupported(&self) -> Vec<&str> {
        let subjects = self.subjects().into_iter();
        let subjects = subjects.filter(|(.., n)| !matches!(n, Next::Works | Next::Unlikely));
        subjects.map(|(id, ..)| id).collect()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a report always serializes") + "\n"
    }
}

/// Bytes in hexadecimal, without the zeros at the end that fill up most reports.
pub fn hex(bytes: &[u8]) -> String {
    let end = bytes.iter().rposition(|b| *b != 0).map_or(0, |last| last + 1);
    bytes[..end].iter().map(|b| format!("{b:02x}")).collect()
}

/// Overwrites with `*` whatever looks like a serial number: eight or more letters and digits in a
/// row, most of them digits, with one or two bytes each. Colors and commands practically never do.
pub fn hide_serials(bytes: &mut [u8]) {
    let is_serial =
        |length: usize, digits: usize| length >= 8 && digits >= 6 && digits * 2 > length;
    for run in bytes.chunk_by_mut(|a, b| a.is_ascii_alphanumeric() == b.is_ascii_alphanumeric()) {
        if is_serial(run.len(), run.iter().filter(|b| b.is_ascii_digit()).count()) {
            run.fill(b'*');
        }
    }
    // UTF-16, which may begin at an odd place.
    let is_wide = |c: &[u8; 2]| c[0].is_ascii_alphanumeric() && c[1] == 0;
    for start in 0..bytes.len().min(2) {
        let (units, _) = bytes[start..].as_chunks_mut::<2>();
        for run in units.chunk_by_mut(|a, b| is_wide(a) == is_wide(b)) {
            let digits = run.iter().filter(|c| is_wide(c) && c[0].is_ascii_digit()).count();
            if is_serial(run.len(), digits) {
                run.iter_mut().for_each(|c| c[0] = b'*');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_numbers_are_hidden_and_versions_are_not() {
        let hidden = |text: &str| {
            let mut bytes = text.as_bytes().to_vec();
            hide_serials(&mut bytes);
            String::from_utf8(bytes).unwrap()
        };
        assert_eq!(hidden("A\u{0}260115200005\u{1}x"), "A\u{0}************\u{1}x");
        assert_eq!(hidden("PM2143H07012345"), "***************");
        for harmless in ["AULA3-AR42-0207", "G502 HERO Gaming", "1.2.3", "Backlight123456"] {
            assert_eq!(hidden(harmless), harmless);
        }
        for start in ["", "\u{41}", "\u{12}\u{3}"] {
            let wide = |text: &str| {
                let text = text.bytes().flat_map(|b| [b, 0]);
                start.bytes().chain(text).collect::<Vec<u8>>()
            };
            let mut serial = wide("9876543210");
            hide_serials(&mut serial);
            assert_eq!(serial, wide("**********"));
            let mut name = wide("G502 HERO");
            hide_serials(&mut name);
            assert_eq!(name, wide("G502 HERO"));
        }
        let mut colors = [255, 0, 0, 0, 255, 0, 48, 48, 48, 0, 0, 0];
        hide_serials(&mut colors);
        assert_eq!(colors[6..9], [48; 3]);
    }

    #[test]
    fn only_the_zeros_at_the_end_are_left_out() {
        assert_eq!(hex(&[0x41, 0, 5, 0, 0]), "410005");
        assert_eq!(hex(&[0, 0]), "");
    }
}
