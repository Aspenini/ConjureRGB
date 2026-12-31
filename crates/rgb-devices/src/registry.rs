//! Every piece of hardware the application recognises, in one table.
//!
//! Matching is by bus identifiers, never by the name a device gives itself. Where several boards
//! share an identifier, the board's name in the firmware has to match too. Anything not listed
//! is left alone. An entry with [`Protocol::None`] is recognised so the user can be told why it is
//! not driven; no driver will open it.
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
    /// The logo and ARGB headers behind ASUS's controller 0B05:1CD2.
    AsusNeo,
    /// The ARGB headers behind ASUS's documented Aura controllers.
    AsusAura,
    /// iBUYPOWER's Chimera KM10 set.
    ChimeraKeyboard,
    ChimeraMouse,
    None,
}

impl Protocol {
    pub fn driver_name(self) -> &'static str {
        match self {
            Protocol::LogitechColorLeds => "logitech-color-leds",
            Protocol::MsiBlackwell => "msi-blackwell",
            Protocol::AsusNeo => "asus-neo",
            Protocol::AsusAura => "asus-aura",
            Protocol::ChimeraKeyboard | Protocol::ChimeraMouse => "ibuypower-chimera",
            Protocol::None => "",
        }
    }
}

/// The single HID collection a driver talks to. A device has several; matching all parts means one
/// physical device yields one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HidMatch {
    pub vendor: u16,
    pub product: u16,
    pub interface: Option<u8>,
    pub usage_page: u16,
    pub usage: u16,
    /// Length of its feature reports, where a device has several collections with the same usage.
    pub feature: Option<u16>,
    /// Needed besides, where boards that differ share all of the above.
    pub only: Option<Only>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Only {
    /// The mainboard's product name, as its firmware reports it.
    pub board: &'static str,
    /// The device's USB revision.
    pub revision: u16,
}

/// A HID collection that is present.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HidId {
    pub vendor: u16,
    pub product: u16,
    pub revision: u16,
    pub interface: Option<u8>,
    pub usage_page: u16,
    pub usage: u16,
    /// Length of its feature reports in bytes, with the id. 0 if it has none.
    pub feature: u16,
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
    /// What the owner of a real one found to show mixed colors right; 1 changes nothing.
    pub gamma: f64,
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

const CARD_UNTESTED: Status = Status::Experimental(
    "This driver works on the RTX 5090 Gaming Trio OC. Other lighting software sends this card the \
     same commands, but nobody has confirmed this driver on it yet.",
);

const fn hid(vendor: u16, product: u16, interface: u8, usage_page: u16, usage: u16) -> Match {
    Match::Hid(HidMatch {
        vendor,
        product,
        interface: Some(interface),
        usage_page,
        usage,
        feature: None,
        only: None,
    })
}

/// Half of a Chimera KM10 set. Its other collections of the same usage take shorter or longer
/// reports, which are not for the lights.
const fn chimera(
    name: &'static str,
    category: Category,
    product: u16,
    protocol: Protocol,
    zones: fn() -> Vec<Zone>,
) -> Entry {
    Entry {
        name,
        manufacturer: "iBUYPOWER",
        category,
        matches: Match::Hid(HidMatch {
            vendor: 0x3402,
            product,
            interface: Some(1),
            usage_page: 0xff00,
            usage: 0x0001,
            feature: Some(33),
            only: None,
        }),
        protocol,
        status: Status::Experimental(
            "Other lighting software describes the commands for this model, but nobody has confirmed \
             this driver on a real one yet. Close HYTE Nexus first.",
        ),
        zones,
        exit_actions: &[
            ExitKind::Release,
            ExitKind::TurnOff,
            ExitKind::KeepLast,
            ExitKind::StaticColor,
        ],
        max_fps: 30.0,
        gamma: 1.0,
    }
}

const fn msi(device: u16, subdevice: u16) -> Match {
    Match::Pci(PciMatch { vendor: 0x10de, device, subvendor: 0x1462, subdevice })
}

const fn gaming_trio(name: &'static str, device: u16, subdevice: u16, status: Status) -> Entry {
    Entry {
        name,
        manufacturer: "MSI",
        category: Category::GraphicsCard,
        matches: msi(device, subdevice),
        protocol: Protocol::MsiBlackwell,
        status,
        zones: gaming_trio_zones,
        exit_actions: &[ExitKind::TurnOff, ExitKind::KeepLast, ExitKind::StaticColor],
        max_fps: 30.0,
        gamma: 1.0,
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

/// The controller cannot tell what is plugged into a header, so each starts without LEDs.
fn asus_headers() -> Vec<Zone> {
    let header = |id, name| Zone { resizable_to: Some(120), ..Zone::strip(id, name, 0, 0.5) };
    vec![
        header("header-1", "ARGB header 1"),
        header("header-2", "ARGB header 2"),
        header("header-3", "ARGB header 3"),
    ]
}

fn asus_neo_zones() -> Vec<Zone> {
    let mut zones = asus_headers();
    zones.insert(0, Zone::new("logo", "Logo", vec![[0.5, 0.5]]));
    zones
}

/// The lights go around the edge, clockwise from the right end of the bottom.
fn chimera_keyboard_zones() -> Vec<Zone> {
    let bottom = (1..=9).rev().map(|x| [x, 5]);
    let left = (1..=4).rev().map(|y| [0, y]);
    let top = (1..=7).map(|x| [x, 0]);
    let right = [[8, 1], [9, 1], [10, 3], [10, 5]];
    let cells = bottom.chain(left).chain(top).chain(right);
    let leds = cells.map(|[x, y]| [x as f32 / 10.0, y as f32 / 5.0]).collect();
    vec![Zone::new("edge", "Edge", leds)]
}

fn chimera_mouse_zones() -> Vec<Zone> {
    vec![Zone::new("spine", "Spine", vec![[0.5, 0.0], [0.5, 0.5], [0.5, 1.0]])]
}

pub static REGISTRY: &[Entry] = &[
    Entry {
        name: "G502 HERO",
        manufacturer: "Logitech",
        category: Category::Mouse,
        // The long-report HID++ collection.
        matches: hid(0x046d, 0xc08b, 1, 0xff00, 0x0002),
        protocol: Protocol::LogitechColorLeds,
        status: Status::Verified,
        zones: two_zone_mouse,
        exit_actions: &[
            ExitKind::Release,
            ExitKind::TurnOff,
            ExitKind::KeepLast,
            ExitKind::StaticColor,
        ],
        max_fps: 30.0,
        gamma: 1.0,
    },
    gaming_trio("GeForce RTX 5090 Gaming Trio OC", 0x2b85, 0x5303, Status::Verified),
    gaming_trio("GeForce RTX 5080 Gaming Trio OC", 0x2c02, 0x5315, CARD_UNTESTED),
    gaming_trio("GeForce RTX 5070 Ti Gaming Trio OC", 0x2c05, 0x5315, CARD_UNTESTED),
    gaming_trio("GeForce RTX 5070 Gaming Trio", 0x2f04, 0x5322, CARD_UNTESTED),
    // Before the entry for every other board with this controller.
    Entry {
        name: "ROG Strix B850-F Gaming WiFi7 Neo",
        manufacturer: "ASUS",
        category: Category::Motherboard,
        matches: Match::Hid(HidMatch {
            vendor: 0x0b05,
            product: 0x1cd2,
            interface: Some(1),
            usage_page: 0xff0a,
            usage: 0x0001,
            feature: None,
            only: Some(Only { board: "ROG STRIX B850-F GAMING WIFI7 NEO", revision: 0x0100 }),
        }),
        protocol: Protocol::AsusNeo,
        status: Status::Experimental(
            "The logo and the ARGB headers of this board have shown the right colors, but not yet \
             with this version of the driver. Set the number of LEDs on each header after turning \
             it on; until then only the logo is lit.",
        ),
        zones: asus_neo_zones,
        exit_actions: &[
            ExitKind::Rainbow,
            ExitKind::TurnOff,
            ExitKind::KeepLast,
            ExitKind::StaticColor,
        ],
        // As often as ASUS's software sends a picture. The fourth recording has 12.8 a second.
        max_fps: 12.8,
        // Orange looked pale on the fans without it.
        gamma: 2.5,
    },
    Entry {
        name: "Aura LED Controller",
        manufacturer: "ASUS",
        category: Category::Motherboard,
        matches: hid(0x0b05, 0x1cd2, 1, 0xff0a, 0x0001),
        protocol: Protocol::None,
        status: Status::Unsupported(
            "Several boards share this Aura controller (USB 0B05:1CD2). Its commands have been \
             tried only on the ROG Strix B850-F Gaming WiFi7 Neo, and this is another board or \
             another revision, so nothing is sent to it.",
        ),
        zones: Vec::new,
        exit_actions: &[],
        max_fps: 0.0,
        gamma: 1.0,
    },
    // This board has no lights of its own.
    Entry {
        name: "B860M MAX GAMING AX",
        manufacturer: "ASUS",
        category: Category::Motherboard,
        matches: Match::Hid(HidMatch {
            vendor: 0x0b05,
            product: 0x19af,
            interface: Some(2),
            usage_page: 0xff72,
            usage: 0x00a1,
            feature: None,
            only: Some(Only { board: "B860M MAX GAMING AX", revision: 0x0100 }),
        }),
        protocol: Protocol::AsusAura,
        status: Status::Experimental(
            "Other lighting software sends this controller the same commands, but nobody has \
             confirmed this driver on a real board yet. Set the number of LEDs on each header after \
             turning it on; until then nothing is lit.",
        ),
        zones: asus_headers,
        exit_actions: &[ExitKind::TurnOff, ExitKind::KeepLast, ExitKind::StaticColor],
        max_fps: 30.0,
        gamma: 1.0,
    },
    chimera(
        "Chimera KM10 Keyboard",
        Category::Keyboard,
        0x0305,
        Protocol::ChimeraKeyboard,
        chimera_keyboard_zones,
    ),
    chimera(
        "Chimera KM10 Mouse",
        Category::Mouse,
        0x0201,
        Protocol::ChimeraMouse,
        chimera_mouse_zones,
    ),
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
        gamma: 1.0,
    },
];

/// The first entry for a collection. `board` is the name of the mainboard it was found on.
pub fn find_hid(id: HidId, board: &str) -> Option<&'static Entry> {
    REGISTRY.iter().find(|e| {
        matches!(e.matches, Match::Hid(m) if m.vendor == id.vendor && m.product == id.product
            && (m.interface.is_none() || m.interface == id.interface)
            && m.usage_page == id.usage_page && m.usage == id.usage
            && m.feature.is_none_or(|f| f == id.feature) && m.is_for(id, board))
    })
}

impl HidMatch {
    /// Whether the board is the right one, if that matters.
    fn is_for(&self, id: HidId, board: &str) -> bool {
        self.only.is_none_or(|o| o.board == board && o.revision == id.revision)
    }
}

pub fn find_pci(id: PciMatch) -> Option<&'static Entry> {
    REGISTRY.iter().find(|e| e.matches == Match::Pci(id))
}

/// Whether any entry, supported or not, is for the USB device this collection belongs to. Generic
/// backends use it to leave devices with a specific entry alone.
pub fn knows_usb(id: HidId, board: &str) -> bool {
    REGISTRY.iter().any(|e| {
        matches!(e.matches, Match::Hid(m) if m.vendor == id.vendor && m.product == id.product
            && m.is_for(id, board))
    })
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
        let mouse = HidId {
            vendor: 0x046d,
            product: 0xc08b,
            revision: 0x2703,
            interface: Some(1),
            usage_page: 0xff00,
            usage: 2,
            feature: 0,
        };
        assert_eq!(find_hid(mouse, "").unwrap().name, "G502 HERO");
        let pointer = HidId { interface: Some(0), usage_page: 0x0001, ..mouse };
        for other in [HidId { usage: 1, ..mouse }, pointer, HidId { product: 0xc08c, ..mouse }] {
            assert!(find_hid(other, "").is_none(), "{other:?}");
        }
        let gpu = PciMatch { vendor: 0x10de, device: 0x2b85, subvendor: 0x1462, subdevice: 0x5303 };
        assert!(find_pci(gpu).is_some());
        assert!(find_pci(PciMatch { subvendor: 0x1043, ..gpu }).is_none(), "another maker's card");
    }

    /// The vendor collections of the KM10 set, as a hardware report lists them.
    #[test]
    fn one_collection_of_each_chimera_device_is_for_the_lights() {
        let collections = |product, revision, features: &[u16]| {
            let id = |feature| HidId {
                vendor: 0x3402,
                product,
                revision,
                interface: Some(1),
                usage_page: 0xff00,
                usage: 1,
                feature,
            };
            features.iter().filter_map(|f| find_hid(id(*f), "")).map(|e| e.name).collect::<Vec<_>>()
        };
        assert_eq!(collections(0x0305, 0x1101, &[6, 33]), ["Chimera KM10 Keyboard"]);
        assert_eq!(collections(0x0201, 0x0100, &[520, 0, 6, 33]), ["Chimera KM10 Mouse"]);
        assert_eq!(chimera_keyboard_zones()[0].leds.len(), 24);
    }

    #[test]
    fn documented_aura_controller_is_driven_only_on_the_known_board() {
        let id = HidId {
            vendor: 0x0b05,
            product: 0x19af,
            revision: 0x0100,
            interface: Some(2),
            usage_page: 0xff72,
            usage: 0xa1,
            feature: 0,
        };
        let known = "B860M MAX GAMING AX";
        assert_eq!(find_hid(id, known).unwrap().protocol, Protocol::AsusAura);
        assert!(knows_usb(id, known));
        for (id, board) in
            [(id, "TUF GAMING B860M-PLUS WIFI"), (HidId { revision: 0x0200, ..id }, known)]
        {
            assert!(find_hid(id, board).is_none());
            assert!(!knows_usb(id, board), "a LampArray there is still found");
        }
    }

    #[test]
    fn shared_aura_controller_is_driven_only_on_the_known_board() {
        let id = HidId {
            vendor: 0x0b05,
            product: 0x1cd2,
            revision: 0x0100,
            interface: Some(1),
            usage_page: 0xff0a,
            usage: 1,
            feature: 0,
        };
        let known = "ROG STRIX B850-F GAMING WIFI7 NEO";
        let e = find_hid(id, known).unwrap();
        assert_eq!(e.protocol, Protocol::AsusNeo);
        assert!(matches!(e.support(), Support::Experimental { .. }), "it needs confirmation");
        for (id, board) in [
            (id, "ROG STRIX B850-A GAMING WIFI7 S NEO"),
            (id, "ROG STRIX B850-F GAMING WIFI"),
            (id, ""),
            (HidId { revision: 0x0101, ..id }, known),
        ] {
            let e = find_hid(id, board).unwrap();
            assert_eq!(e.protocol, Protocol::None, "{board}");
            assert!(matches!(e.support(), Support::Unsupported { .. }));
        }
    }
}
