//! Finding devices on Windows and moving bytes to and from them.

mod hid;
mod nvapi;
mod survey;

use crate::asus_aura::Headers;
use crate::asus_neo::Board;
use crate::chimera::{Chimera, Model};
use crate::lamp_array::{self, LampArray};
use crate::logitech::ColorLeds;
use crate::msi::GamingTrio;
use hid::{BoardPort, ChimeraPort, HidPort, Interface, LampPort};
use rgb_core::stable_hash;
use rgb_core::*;
use rgb_devices::registry::{self, Entry, PciMatch, Protocol};
use std::fmt::Write;

pub use survey::survey;

fn describe(entry: &Entry, id: String, connection: Connection, hardware_id: String) -> DeviceInfo {
    DeviceInfo {
        id,
        name: entry.name.into(),
        manufacturer: entry.manufacturer.into(),
        category: entry.category,
        connection,
        support: entry.support(),
        hardware_id,
        driver: entry.protocol.driver_name().into(),
        zones: (entry.zones)(),
        exit_actions: entry.exit_actions.into(),
        max_fps: entry.max_fps,
        gamma: entry.gamma,
        icon: None,
    }
}

/// An id made of the model alone survives moving to another port. Only when there are several of
/// one model does the port have to tell them apart.
fn name_ids(found: &mut [Detected], places: &[String]) {
    let models: Vec<String> = found.iter().map(|d| d.info.hardware_id.clone()).collect();
    for (i, device) in found.iter_mut().enumerate() {
        let model = models[i].to_lowercase().replace([' ', ':'], "-");
        let alone = models.iter().filter(|m| **m == models[i]).count() == 1;
        device.info.id =
            if alone { model } else { format!("{model}-{:08x}", stable_hash(&places[i]) as u32) };
    }
}

pub struct HidBackend;

struct OpenLogitech(Interface);

impl Open for OpenLogitech {
    fn open(&self) -> Result<Opened, DeviceError> {
        let control = Box::new(ColorLeds::open(HidPort::open(&self.0)?)?);
        Ok(Opened { control, zones: None })
    }
}

struct OpenAsusNeo(Interface);

impl Open for OpenAsusNeo {
    fn open(&self) -> Result<Opened, DeviceError> {
        let control = Box::new(Board::open(BoardPort::open(&self.0)?)?);
        Ok(Opened { control, zones: None })
    }
}

struct OpenAsusAura(Interface);

impl Open for OpenAsusAura {
    fn open(&self) -> Result<Opened, DeviceError> {
        let control = Box::new(Headers::open(HidPort::open(&self.0)?)?);
        Ok(Opened { control, zones: None })
    }
}

struct OpenChimera(Interface, Model);

impl Open for OpenChimera {
    fn open(&self) -> Result<Opened, DeviceError> {
        let control = Box::new(Chimera::open(ChimeraPort::open(&self.0)?, self.1)?);
        Ok(Opened { control, zones: None })
    }
}

impl Backend for HidBackend {
    fn name(&self) -> &'static str {
        "USB HID"
    }

    fn detect(&self) -> Result<Vec<Detected>, String> {
        let (mut found, mut places) = (Vec::new(), Vec::new());
        let board = hid::board_name();
        for i in hid::interfaces()? {
            let Some(entry) = registry::find_hid(i.id, &board) else { continue };
            let hardware_id = format!("USB {:04X}:{:04X}", i.id.vendor, i.id.product);
            let info = describe(entry, String::new(), Connection::UsbHid, hardware_id);
            places.push(i.place());
            let open: Option<Box<dyn Open>> = match entry.protocol {
                Protocol::LogitechColorLeds => Some(Box::new(OpenLogitech(i))),
                Protocol::AsusNeo => Some(Box::new(OpenAsusNeo(i))),
                Protocol::AsusAura => Some(Box::new(OpenAsusAura(i))),
                Protocol::ChimeraKeyboard => Some(Box::new(OpenChimera(i, Model::Keyboard))),
                Protocol::ChimeraMouse => Some(Box::new(OpenChimera(i, Model::Mouse))),
                Protocol::MsiBlackwell | Protocol::None => None,
            };
            found.push(Detected { info, open });
        }
        name_ids(&mut found, &places);
        Ok(found)
    }

    fn diagnostics(&self) -> String {
        let board = hid::board_name();
        let mut report = format!("Mainboard: {board}\n");
        // Ordinary keyboard, mouse and headset collections are of no interest here.
        let special = |i: &Interface| i.id.usage_page >= 0xff00 || i.id.usage_page == 0x59;
        for i in hid::interfaces().unwrap_or_default().iter().filter(|i| special(i)) {
            let entry = registry::find_hid(i.id, &board);
            let _ = writeln!(
                report,
                "{:04X}:{:04X} rev {:04X} interface {} page {:04X} usage {:04X} reports \
                 {}/{}/{}: {}",
                i.id.vendor,
                i.id.product,
                i.id.revision,
                i.id.interface.map_or("-".into(), |n| n.to_string()),
                i.id.usage_page,
                i.id.usage,
                i.input,
                i.output,
                i.feature,
                entry.map_or("not recognized", |e| e.name),
            );
        }
        report
    }
}

pub struct NvidiaBackend;

struct OpenMsi(PciMatch);

impl Open for OpenMsi {
    fn open(&self) -> Result<Opened, DeviceError> {
        let control = Box::new(GamingTrio::open(nvapi::LightingBus::open(self.0)?)?);
        Ok(Opened { control, zones: None })
    }
}

impl Backend for NvidiaBackend {
    fn name(&self) -> &'static str {
        "NVIDIA I2C"
    }

    fn detect(&self) -> Result<Vec<Detected>, String> {
        let (mut found, mut places) = (Vec::new(), Vec::new());
        for (id, place) in hid::pci_devices()? {
            let Some(entry) = registry::find_pci(id) else { continue };
            let hardware_id = format!(
                "PCI {:04X}:{:04X} {:04X}:{:04X}",
                id.vendor, id.device, id.subvendor, id.subdevice
            );
            let info = describe(entry, String::new(), Connection::NvidiaI2c, hardware_id);
            let open: Option<Box<dyn Open>> = match entry.protocol {
                Protocol::MsiBlackwell => Some(Box::new(OpenMsi(id))),
                _ => None,
            };
            found.push(Detected { info, open });
            places.push(place);
        }
        name_ids(&mut found, &places);
        Ok(found)
    }

    fn diagnostics(&self) -> String {
        let mut report = String::new();
        for (id, _) in hid::pci_devices().unwrap_or_default() {
            if id.vendor == 0x10de && id.subvendor != 0 {
                let entry = registry::find_pci(id);
                let _ = writeln!(
                    report,
                    "{:04X}:{:04X} {:04X}:{:04X}: {}",
                    id.vendor,
                    id.device,
                    id.subvendor,
                    id.subdevice,
                    entry.map_or("not recognized", |e| e.name),
                );
            }
        }
        report
    }
}

pub struct LampArrayBackend;

struct OpenLamps(Interface);

impl Open for OpenLamps {
    fn open(&self) -> Result<Opened, DeviceError> {
        LampArray::open(LampPort::open(&self.0)?)
    }
}

impl Backend for LampArrayBackend {
    fn name(&self) -> &'static str {
        "HID LampArray"
    }

    fn detect(&self) -> Result<Vec<Detected>, String> {
        let (mut found, mut places) = (Vec::new(), Vec::new());
        let board = hid::board_name();
        for i in hid::interfaces()? {
            let is_array =
                (i.id.usage_page, i.id.usage) == (lamp_array::USAGE_PAGE, lamp_array::USAGE);
            // A device with an entry of its own must not appear a second time.
            if !is_array || registry::knows_usb(i.id, &board) {
                continue;
            }
            let info = DeviceInfo {
                id: String::new(),
                name: "Dynamic Lighting device".into(),
                manufacturer: "Unknown".into(),
                category: Category::Controller,
                connection: Connection::LampArray,
                support: Support::Experimental {
                    note: "It uses an open standard, but this driver has not been confirmed on \
                           real hardware yet."
                        .into(),
                },
                hardware_id: format!("HID {:04X}:{:04X}", i.id.vendor, i.id.product),
                driver: "hid-lamp-array".into(),
                zones: Vec::new(),
                exit_actions: vec![
                    ExitKind::Release,
                    ExitKind::TurnOff,
                    ExitKind::KeepLast,
                    ExitKind::StaticColor,
                ],
                max_fps: 20.0,
                gamma: 1.0,
                icon: None,
            };
            places.push(i.place());
            found.push(Detected { info, open: Some(Box::new(OpenLamps(i))) });
        }
        name_ids(&mut found, &places);
        Ok(found)
    }
}
