//! Every piece of hardware the application recognises, in one table.
//!
//! Matching is by bus identifiers only, never by a product name. Anything not listed is left
//! alone. An entry with [`Protocol::None`] is recognised so the user can be told why it is not
//! driven; no driver will open it.
//!
//! `docs/hardware/` gives the sources, status and limits of each protocol. Keep the two together.

use rgb_core::{Category, ExitKind, Support, Zone};

/// Which driver speaks to a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Logitech HID++ 2.0, feature 0x8070 (Color LED Effects).
    LogitechColorLeds,
    /// MSI's lighting controller on GeForce RTX 50 cards, over the GPU's I²C port 1.
    MsiBlackwell,
    None,
}

impl Protocol {
    pub fn driver_name(self) -> &'static str {
        match self {
            Protocol::LogitechColorLeds => "logitech-color-leds",
            Protocol::MsiBlackwell => "msi-blackwell",
            Protocol::None => "",
        }
    }
}

/// The single HID collection a driver talks to. A device has several; matching all four parts
/// means one physical device yields one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HidMatch {
    pub vendor: u16,
    pub product: u16,
    pub interface: Option<u8>,
    pub usage_page: u16,
    pub usage: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciMatch {
    pub vendor: u16,
    pub device: u16,
    pub subvendor: u16,
    pub subdevice: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Hid(HidMatch),
    Pci(PciMatch),
}

#[derive(Debug, Clone, Copy)]
pub enum Status {
    Verified,
    Experimental(&'static str),
    Unsupported(&'static str),
}

pub struct Entry {
    pub name: &'static str,
    pub manufacturer: &'static str,
    pub category: Category,
    pub matches: Match,
    pub protocol: Protocol,
    pub status: Status,
    pub zones: fn() -> Vec<Zone>,
    pub exit_actions: &'static [ExitKind],
    pub max_fps: f32,
}

impl Entry {
    pub fn support(&self) -> Support {
        match self.status {
            Status::Verified => Support::Verified,
            Status::Experimental(note) => Support::Experimental { note: note.into() },
            Status::Unsupported(reason) => Support::Unsupported { reason: reason.into() },
        }
    }
}

const MOUSE_UNTESTED: &str = "Its protocol is documented by two independent projects, but this \
    driver has not been confirmed on real hardware yet.";
const CARD_UNTESTED: &str = "Its commands follow other lighting software that supports this exact \
    card, but this driver has not been confirmed on real hardware yet.";

const fn hid(vendor: u16, product: u16, interface: u8, usage_page: u16, usage: u16) -> Match {
    Match::Hid(HidMatch { vendor, product, interface: Some(interface), usage_page, usage })
}

const fn msi(device: u16, subdevice: u16) -> Match {
    Match::Pci(PciMatch { vendor: 0x10de, device, subvendor: 0x1462, subdevice })
}

const fn gaming_trio(name: &'static str, device: u16, subdevice: u16) -> Entry {
    Entry {
        name,
        manufacturer: "MSI",
        category: Category::GraphicsCard,
        matches: msi(device, subdevice),
        protocol: Protocol::MsiBlackwell,
        status: Status::Experimental(CARD_UNTESTED),
        zones: gaming_trio_zones,
        exit_actions: &[ExitKind::TurnOff, ExitKind::KeepLast, ExitKind::StaticColor],
        max_fps: 30.0,
    }
}

/// Six addressable groups; the fan strips are mirrored above and below the fans.
fn gaming_trio_zones() -> Vec<Zone> {
    vec![
        Zone::new("logo", "Logo", vec![[0.0, 0.0], [0.1, 0.0], [0.2, 0.0]]),
        Zone::new("fans", "Fan strips", vec![[0.8, 0.5], [1.0, 0.5], [0.7, 1.0]]),
    ]
}

fn two_zone_mouse() -> Vec<Zone> {
    vec![
        Zone::new("primary", "Primary", vec![[0.2, 0.4]]),
        Zone::new("logo", "Logo", vec![[0.5, 0.9]]),
    ]
}

pub static REGISTRY: &[Entry] = &[
    Entry {
        name: "G502 HERO",
        manufacturer: "Logitech",
        category: Category::Mouse,
        // The long-report HID++ collection.
        matches: hid(0x046d, 0xc08b, 1, 0xff00, 0x0002),
        protocol: Protocol::LogitechColorLeds,
        status: Status::Experimental(MOUSE_UNTESTED),
        zones: two_zone_mouse,
        exit_actions: &[
            ExitKind::Release,
            ExitKind::TurnOff,
            ExitKind::KeepLast,
            ExitKind::StaticColor,
        ],
        max_fps: 30.0,
    },
    gaming_trio("GeForce RTX 5090 Gaming Trio OC", 0x2b85, 0x5303),
    gaming_trio("GeForce RTX 5080 Gaming Trio OC", 0x2c02, 0x5315),
    gaming_trio("GeForce RTX 5070 Ti Gaming Trio OC", 0x2c05, 0x5315),
    gaming_trio("GeForce RTX 5070 Gaming Trio", 0x2f04, 0x5322),
    Entry {
        name: "Aura LED Controller",
        manufacturer: "ASUS",
        category: Category::Motherboard,
        matches: hid(0x0b05, 0x1cd2, 1, 0xff0a, 0x0001),
        protocol: Protocol::None,
        status: Status::Unsupported(
            "This is a newer Aura controller (USB 0B05:1CD2). Its interface differs from every \
             documented Aura controller and no public source describes its protocol, so nothing \
             is sent to it.",
        ),
        zones: Vec::new,
        exit_actions: &[],
        max_fps: 0.0,
    },
    Entry {
        name: "Sonix-based keyboard",
        manufacturer: "Unknown",
        category: Category::Keyboard,
        matches: hid(0x0c45, 0x652f, 1, 0xff1c, 0x0092),
        protocol: Protocol::None,
        status: Status::Unsupported(
            "Many brands share this controller ID (USB 0C45:652F) with different layouts. Only \
             one public source describes its protocol, so it is not driven until that is \
             confirmed for this model.",
        ),
        zones: Vec::new,
        exit_actions: &[],
        max_fps: 0.0,
    },
];

pub fn find_hid(
    vendor: u16,
    product: u16,
    interface: Option<u8>,
    usage_page: u16,
    usage: u16,
) -> Option<&'static Entry> {
    REGISTRY.iter().find(|e| {
        matches!(e.matches, Match::Hid(m) if m.vendor == vendor && m.product == product
            && (m.interface.is_none() || m.interface == interface)
            && m.usage_page == usage_page && m.usage == usage)
    })
}

pub fn find_pci(id: PciMatch) -> Option<&'static Entry> {
    REGISTRY.iter().find(|e| e.matches == Match::Pci(id))
}

/// Whether any entry, supported or not, is for this USB device. Generic backends use it to leave
/// devices with a specific entry alone.
pub fn knows_usb(vendor: u16, product: u16) -> bool {
    REGISTRY
        .iter()
        .any(|e| matches!(e.matches, Match::Hid(m) if m.vendor == vendor && m.product == product))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_distinct_and_consistent() {
        for (i, e) in REGISTRY.iter().enumerate() {
            assert!(REGISTRY[..i].iter().all(|o| o.matches != e.matches), "{} twice", e.name);
            let supported = !matches!(e.status, Status::Unsupported(_));
            assert_eq!(supported, e.protocol != Protocol::None, "{}", e.name);
            assert_eq!(supported, e.max_fps > 0.0 && !e.exit_actions.is_empty(), "{}", e.name);
            assert!(!e.exit_actions.contains(&ExitKind::RestorePrevious), "{}", e.name);
        }
    }

    #[test]
    fn matching_needs_every_identifier() {
        assert_eq!(find_hid(0x046d, 0xc08b, Some(1), 0xff00, 2).unwrap().name, "G502 HERO");
        assert!(find_hid(0x046d, 0xc08b, Some(1), 0xff00, 1).is_none(), "another collection");
        assert!(find_hid(0x046d, 0xc08b, Some(0), 0x0001, 2).is_none(), "the pointer itself");
        assert!(find_hid(0x046d, 0xc08c, Some(1), 0xff00, 2).is_none(), "another product");
        let gpu = PciMatch { vendor: 0x10de, device: 0x2b85, subvendor: 0x1462, subdevice: 0x5303 };
        assert!(find_pci(gpu).is_some());
        assert!(find_pci(PciMatch { subvendor: 0x1043, ..gpu }).is_none(), "another maker's card");
    }

    #[test]
    fn unknown_aura_controller_is_never_driven() {
        let e = find_hid(0x0b05, 0x1cd2, Some(1), 0xff0a, 1).unwrap();
        assert_eq!(e.protocol, Protocol::None);
        assert!(matches!(e.support(), Support::Unsupported { .. }));
    }
}
