//! Everything Windows knows about devices that may have lights, for a hardware report.
//!
//! Nothing is sent to a device unless the user asked for that, and then only the questions in
//! [`crate::questions`], and only to devices without a driver here. Serial numbers are part of a
//! device's path in Windows. The path is used to read the device and is not in the report.

use super::hid::{self, DeviceSet, Interface};
use crate::lamp_array;
use crate::questions::{self, Family};
use rgb_core::hardware::*;
use rgb_devices::registry::{self, Protocol};
use std::collections::BTreeMap;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::DEVPKEY_Device_BusReportedDeviceDesc;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

/// Drivers that let programs talk to a device directly, as some lighting software does.
const DIRECT: [&str; 3] = ["winusb", "libusbk", "libusb0"];

pub fn survey(ask: bool) -> Hardware {
    let mut problems = Vec::new();
    let mut note = |what: &str, e: String| problems.push(format!("{what}: {e}"));
    let board = board();
    let mut usb = devices(&nodes("USB").unwrap_or_else(|e| {
        note("USB devices", e);
        Vec::new()
    }));
    let interfaces = hid::interfaces().unwrap_or_else(|e| {
        note("HID devices", e);
        Vec::new()
    });
    for i in &interfaces {
        add_collection(&mut usb, i, &board.name);
    }
    for device in usb.values_mut() {
        let key = |c: &Collection| (c.interface, c.usage_page.clone(), c.usage.clone());
        device.collections.sort_by_key(key);
    }
    for i in &interfaces {
        let Some(device) = usb.get_mut(&usb_id(i.id.vendor, i.id.product)) else { continue };
        let Some(family) = questions::family(i.id, i.input, i.output) else { continue };
        if device.next == Next::Works || device.asked.is_some() {
            continue;
        }
        device.next = match family {
            Family::Logitech => Next::Ask,
            Family::Aura => Next::Known,
            Family::AuraNeo => Next::Record,
        };
        if !ask {
            continue;
        }
        match hid::HidPort::open(i) {
            Ok(port) => {
                let asked = questions::ask(family, port);
                let answered = asked.exchanges.iter().any(|e| e.answer.is_some());
                if family == Family::Logitech && answered {
                    device.next = if asked.lights { Next::Known } else { Next::Record };
                }
                device.asked = Some(asked);
            }
            Err(e) => note(&device.id, format!("could not be asked: {e}")),
        }
    }
    let graphics = match nodes("PCI") {
        Ok(nodes) => nodes.iter().filter_map(card).collect(),
        Err(e) => {
            note("graphics cards", e);
            Vec::new()
        }
    };
    Hardware {
        kind: KIND.into(),
        version: VERSION,
        windows: hid::machine_text(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        ),
        board,
        usb: usb.into_values().collect(),
        graphics,
        problems,
        ..Hardware::default()
    }
}

fn board() -> Board {
    let read = |value| hid::machine_text(hid::FIRMWARE, value);
    Board {
        maker: read("BaseBoardManufacturer"),
        name: hid::board_name(),
        version: read("BaseBoardVersion"),
        firmware: read("BIOSVersion"),
        pc_maker: read("SystemManufacturer"),
        pc_name: read("SystemProductName"),
    }
}

fn usb_id(vendor: u16, product: u16) -> String {
    format!("{vendor:04X}:{product:04X}")
}

fn unknown(id: &str) -> UsbDevice {
    UsbDevice {
        id: id.into(),
        revision: String::new(),
        name: String::new(),
        entry: None,
        next: Next::Unlikely,
        interfaces: Vec::new(),
        collections: Vec::new(),
        asked: None,
    }
}

/// A device in Windows' tree.
#[derive(Debug, Default)]
struct Node {
    /// `USB\VID_046D&PID_C08B&MI_01`, without the part that may be a serial number.
    model: String,
    hardware_id: String,
    compatible_id: String,
    /// The driver, or for PCI what kind of device it is.
    driver: String,
    class: String,
    description: String,
    /// What the device calls itself.
    name: String,
}

/// The hexadecimal number after `name`.
fn number(text: &str, name: &str, digits: usize) -> Option<u16> {
    let after = text.split(name).nth(1)?;
    u16::from_str_radix(after.get(..digits)?, 16).ok()
}

/// `03/01/02` for `USB\Class_03&SubClass_01&Prot_02`, which may have more in front.
fn usb_class(compatible_id: &str) -> String {
    let part = |name| compatible_id.split(['\\', '&']).find_map(|p| p.strip_prefix(name));
    match [part("Class_"), part("SubClass_"), part("Prot_")] {
        [Some(class), Some(subclass), Some(protocol)] => format!("{class}/{subclass}/{protocol}"),
        _ => String::new(),
    }
}

/// USB devices by id.
fn devices(nodes: &[Node]) -> BTreeMap<String, UsbDevice> {
    let mut usb = BTreeMap::new();
    nodes.iter().for_each(|n| add_node(&mut usb, n));
    for device in usb.values_mut() {
        // The parent of several interfaces is not one itself.
        if device.interfaces.iter().any(|i| i.number.is_some()) {
            device.interfaces.retain(|i| i.number.is_some());
        }
        device.interfaces.sort_by_key(|i| i.number);
    }
    usb
}

fn add_node(usb: &mut BTreeMap<String, UsbDevice>, node: &Node) {
    let model = node.model.to_uppercase();
    let (Some(vendor), Some(product)) = (number(&model, "VID_", 4), number(&model, "PID_", 4))
    else {
        return;
    };
    let driver = node.driver.to_lowercase();
    if driver.starts_with("usbhub") {
        return;
    }
    let id = usb_id(vendor, product);
    let device = usb.entry(id.clone()).or_insert_with(|| unknown(&id));
    let interface = number(&model, "&MI_", 2).map(|n| n as u8);
    if interface.is_none() {
        let name = if node.name.is_empty() { &node.description } else { &node.name };
        device.name.clone_from(name);
        let revision = number(&node.hardware_id.to_uppercase(), "REV_", 4);
        device.revision = revision.map(|r| format!("{r:04X}")).unwrap_or_default();
    }
    // Two devices of the same model look the same.
    if device.interfaces.iter().any(|i| i.number == interface) {
        return;
    }
    if DIRECT.contains(&driver.as_str()) && device.next == Next::Unlikely {
        device.next = Next::Record;
    }
    device.interfaces.push(UsbInterface {
        number: interface,
        name: node.name.clone(),
        driver: node.driver.clone(),
        usb_class: usb_class(&node.compatible_id),
    });
}

fn add_collection(usb: &mut BTreeMap<String, UsbDevice>, i: &Interface, board: &str) {
    let id = usb_id(i.id.vendor, i.id.product);
    let device = usb.entry(id.clone()).or_insert_with(|| unknown(&id));
    let collection = Collection {
        interface: i.id.interface,
        usage_page: format!("{:04X}", i.id.usage_page),
        usage: format!("{:04X}", i.id.usage),
        input: i.input,
        output: i.output,
        feature: i.feature,
        fields: hid::fields(i),
    };
    if device.collections.contains(&collection) {
        return;
    }
    if device.revision.is_empty() {
        device.revision = format!("{:04X}", i.id.revision);
    }
    let is_array = (i.id.usage_page, i.id.usage) == (lamp_array::USAGE_PAGE, lamp_array::USAGE);
    if let Some(entry) = registry::find_hid(i.id, board) {
        device.entry = Some(entry.name.into());
        if entry.protocol != Protocol::None {
            device.next = Next::Works;
        }
    } else if is_array && !registry::knows_usb(i.id.vendor, i.id.product) {
        device.next = Next::Works;
    }
    if collection.is_vendor() && (i.output > 0 || i.feature > 0) && device.next == Next::Unlikely {
        device.next = Next::Record;
    }
    device.collections.push(collection);
}

fn card(node: &Node) -> Option<Graphics> {
    if node.class != "Display" {
        return None;
    }
    let id = hid::parse_pci(&format!(r"{}\", node.model))?.0;
    let entry = registry::find_pci(id);
    let works = entry.is_some_and(|e| e.protocol != Protocol::None);
    Some(Graphics {
        id: format!(
            "{:04X}:{:04X} {:04X}:{:04X}",
            id.vendor, id.device, id.subvendor, id.subdevice
        ),
        name: node.description.clone(),
        entry: entry.map(|e| e.name.into()),
        next: if works { Next::Works } else { Next::LookUp },
    })
}

/// Every device present on a bus.
fn nodes(bus: &str) -> Result<Vec<Node>, String> {
    let bus: Vec<u16> = bus.encode_utf16().chain([0]).collect();
    // SAFETY: the pointers are valid or null as allowed.
    let set = unsafe {
        let flags = DIGCF_PRESENT | DIGCF_ALLCLASSES;
        SetupDiGetClassDevsW(null(), bus.as_ptr(), null_mut(), flags)
    };
    if set == INVALID_HANDLE_VALUE as HDEVINFO {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let set = DeviceSet(set);
    let mut found = Vec::new();
    for index in 0.. {
        let size = size_of::<SP_DEVINFO_DATA>() as u32;
        let mut data = SP_DEVINFO_DATA { cbSize: size, ..Default::default() };
        let mut id = [0u16; 256];
        // SAFETY: the set, the data and the buffer are valid for the lengths given.
        unsafe {
            if SetupDiEnumDeviceInfo(set.0, index, &mut data) == 0 {
                break;
            }
            let length = id.len() as u32;
            if SetupDiGetDeviceInstanceIdW(set.0, &data, id.as_mut_ptr(), length, null_mut()) == 0 {
                continue;
            }
        }
        let instance = hid::text(&id);
        let model = instance.rsplit_once('\\').map_or("", |(model, _)| model);
        let property = |which| property(&set, &data, which);
        found.push(Node {
            model: model.into(),
            hardware_id: property(SPDRP_HARDWAREID),
            compatible_id: property(SPDRP_COMPATIBLEIDS),
            driver: property(SPDRP_SERVICE),
            class: property(SPDRP_CLASS),
            description: property(SPDRP_DEVICEDESC),
            name: reported_name(&set, &data),
        });
    }
    Ok(found)
}

/// A text about a device, or the first one of a list. Empty if there is none.
fn property(set: &DeviceSet, data: &SP_DEVINFO_DATA, which: SETUP_DI_REGISTRY_PROPERTY) -> String {
    let mut value = [0u16; 1024];
    // SAFETY: the set and the data are valid, and the buffer has the size given in bytes.
    let ok = unsafe {
        let (buffer, size) = (value.as_mut_ptr().cast(), size_of_val(&value) as u32);
        SetupDiGetDeviceRegistryPropertyW(set.0, data, which, null_mut(), buffer, size, null_mut())
    };
    if ok == 0 { String::new() } else { hid::text(&value) }
}

/// The product name Windows read when the device was plugged in.
fn reported_name(set: &DeviceSet, data: &SP_DEVINFO_DATA) -> String {
    let mut value = [0u16; 256];
    let mut kind = 0;
    // SAFETY: the set and the data are valid, and the buffer has the size given in bytes.
    let ok = unsafe {
        let (buffer, size) = (value.as_mut_ptr().cast(), size_of_val(&value) as u32);
        let key = &DEVPKEY_Device_BusReportedDeviceDesc;
        SetupDiGetDevicePropertyW(set.0, data, key, &mut kind, buffer, size, null_mut(), 0)
    };
    if ok == 0 { String::new() } else { hid::text(&value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(model: &str, driver: &str, name: &str) -> Node {
        Node {
            model: model.into(),
            hardware_id: format!("{model}&REV_0110"),
            compatible_id: r"USB\COMPAT_VID_1234&Class_03&SubClass_00&Prot_00".into(),
            driver: driver.into(),
            name: name.into(),
            ..Node::default()
        }
    }

    #[test]
    fn interfaces_are_gathered_under_their_device() {
        let usb = devices(&[
            node(r"USB\VID_1234&PID_00AB&MI_01", "WinUSB", "Lights"),
            node(r"USB\VID_1234&PID_00AB", "usbccgp", "Fan Hub"),
            node(r"USB\VID_1234&PID_00AB&MI_01", "WinUSB", "Lights"),
            node(r"USB\VID_05E3&PID_0608", "USBHUB3", "Hub"),
            node(r"USB\ROOT_HUB30", "USBHUB3", ""),
            node(r"USB\VID_1058&PID_2631", "USBSTOR", "Disk"),
        ]);

        assert_eq!(usb.len(), 2);
        let hub = &usb["1234:00AB"];
        assert_eq!((hub.name.as_str(), hub.revision.as_str()), ("Fan Hub", "0110"));
        assert_eq!(hub.interfaces.len(), 1);
        assert_eq!(hub.interfaces[0].usb_class, "03/00/00");
        assert_eq!(hub.next, Next::Record);
        assert_eq!(usb["1058:2631"].next, Next::Unlikely);
    }

    /// Looks at this PC without sending anything to its devices.
    #[test]
    fn a_survey_works_and_has_no_paths_in_it() {
        let found = survey(false);
        assert!(!found.windows.is_empty() && found.problems.is_empty(), "{:?}", found.problems);
        assert!(found.usb.iter().all(|d| d.asked.is_none()));
        let json = found.to_json().to_lowercase();
        assert!(!json.contains(r"\\") && !json.contains("vid_"), "{json}");
    }

    /// Asks a real G502 HERO, which the driver's own questions are known to suit.
    #[test]
    #[ignore = "needs the mouse"]
    fn a_real_mouse_answers() {
        let interfaces = hid::interfaces().unwrap();
        let mouse = interfaces.iter().find(|i| {
            i.id.product == 0xc08b
                && questions::family(i.id, i.input, i.output) == Some(Family::Logitech)
        });
        let port = hid::HidPort::open(mouse.expect("a G502 HERO")).unwrap();
        let asked = questions::ask(Family::Logitech, port);
        println!("{asked:#?}");
        assert!(asked.lights);
    }
}
