//! Reads recordings of USB traffic made with USBPcap, on its own or from Wireshark, and keeps what
//! a driver author needs of one device.
//!
//! A recording can hold anything that went over USB, so what is kept is chosen narrowly: one
//! device, no input that could be key presses, and nothing that looks like a serial number.

use rgb_core::hardware::{
    Collection, Direction, Hardware, Recording, UsbDevice, hex, hide_serials,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// More than an hour of an effect. Larger files hold something else besides.
const MOST_BYTES: u64 = 512 * 1024 * 1024;
/// Of transfers that start alike, this many are kept in each stretch of [`STRETCH`] seconds.
/// Moving effects send thousands, and each step the user takes begins a new color or command.
const ALIKE: u32 = 100;
const STRETCH: f64 = 5.0;
const MOST_TRANSFERS: usize = 40_000;

const COLUMNS: &str = "milliseconds; > to the device or < from it; kind of transfer, with the \
    report id or endpoint; interface; bytes; data in hexadecimal without the zeros at the end; xN \
    if it came N times in a row";

/// The link type of USBPcap.
const USBPCAP: u32 = 249;
const INTERRUPT: u8 = 1;
const CONTROL: u8 = 2;
const BULK: u8 = 3;

const AGAIN: &str = "Record again in Wireshark with \"Inject already connected devices \
    descriptors into capture data\" turned on, which it is at first.";

/// Adds what the user knows to a report: the devices it is about, a note, and a recording if it is
/// about one.
pub fn complete(
    report: &mut Hardware,
    about: &[&str],
    note: Option<&str>,
    file: Option<&Path>,
) -> Result<(), String> {
    let mut ids: Vec<String> = Vec::new();
    for about in about {
        let known = report.subjects().into_iter().find(|(id, ..)| id.eq_ignore_ascii_case(about));
        let (id, ..) = known.ok_or(format!("the device {about} is not there"))?;
        if !ids.iter().any(|i| i == id) {
            ids.push(id.into());
        }
    }
    report.about = ids;
    report.note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if let Some(file) = file {
        let [id] = report.about.as_slice() else {
            return Err("say which one device the recording is of".into());
        };
        let device = report.device(id).ok_or("only USB devices can be recorded")?;
        report.recording = Some(read(file, device)?);
    }
    Ok(())
}

/// Reads the part of a recording that is about `device`.
pub fn read(file: &Path, device: &UsbDevice) -> Result<Recording, String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if size > MOST_BYTES {
        return Err("the recording is too large; a few minutes are enough".into());
    }
    parse(&std::fs::read(file).map_err(|e| e.to_string())?, device)
}

pub fn parse(bytes: &[u8], device: &UsbDevice) -> Result<Recording, String> {
    let packets: Vec<Packet> =
        frames(bytes)?.into_iter().filter_map(|(at, data)| Packet::parse(at, data)).collect();
    let bus = Bus::learn(&packets);
    let mine = bus.find(&device.id, &packets)?;
    let mut kept = Kept::default();
    // Questions on the control pipe that wait for their answers.
    let mut asked: HashMap<u64, (String, Option<u8>, bool)> = HashMap::new();
    for p in packets.iter().filter(|p| mine.contains(&p.place)) {
        let interface = bus.endpoints.get(&(p.place, p.endpoint)).copied();
        let number = interface.map(|i| i.number);
        match (p.transfer, p.from_device) {
            (CONTROL, false) => {
                let Some((setup, data)) = p.data.split_first_chunk::<8>() else { continue };
                let on = Some(setup[4]);
                let kind = match (setup[0] >> 5 & 3, setup[1], setup[3]) {
                    // Standard requests are about USB itself.
                    (0, ..) => continue,
                    (1, 0x01 | 0x09, 1) => "input",
                    (1, 0x01 | 0x09, 2) => "output",
                    (1, 0x01 | 0x09, 3) => "feature",
                    (1, ..) => continue,
                    _ => {
                        kept.add(p.at, '>', "control", on, &p.data);
                        asked.insert(p.irp, ("control".into(), on, true));
                        continue;
                    }
                };
                let via = format!("{kind}:{:02x}", setup[2]);
                if setup[0] & 0x80 == 0 {
                    kept.add(p.at, '>', &via, on, data);
                } else {
                    // Feature reports hold settings, never keys.
                    let harmless =
                        kind == "feature" || is_answer(&device.collections, on, setup[2]);
                    asked.insert(p.irp, (via, on, harmless));
                }
            }
            (CONTROL, true) => {
                let Some((via, on, harmless)) = asked.remove(&p.irp) else { continue };
                match harmless {
                    _ if p.data.is_empty() => {}
                    true => kept.add_answer(p.at, &via, on, &p.data),
                    false => kept.recording.private += 1,
                }
            }
            (INTERRUPT | BULK, from) if from == (p.endpoint & 0x80 != 0) && !p.data.is_empty() => {
                let name = if p.transfer == BULK { "bulk" } else { "interrupt" };
                let via = format!("{name}:{:02x}", p.endpoint);
                if !from {
                    kept.add(p.at, '>', &via, number, &p.data);
                } else if interface.is_some_and(|i| i.class == 0xff)
                    || is_answer(&device.collections, number, p.data[0])
                {
                    kept.add_answer(p.at, &via, number, &p.data);
                } else {
                    kept.recording.private += 1;
                }
            }
            _ => {}
        }
    }
    let out = kept.finish(&device.id);
    if !out.transfers.iter().any(|t| t.contains(" > ")) {
        return Err(format!(
            "nothing was sent to {} while recording. Start recording first, then change the lights \
             in its own software",
            device.id
        ));
    }
    Ok(out)
}

/// Whether an input report can only be the device talking to its software: a collection of the
/// maker's own has it, and no ordinary one could. If in doubt, the answer is no.
fn is_answer(collections: &[Collection], interface: Option<u8>, report: u8) -> bool {
    let report = format!("{report:02X}");
    let may_send = |c: &&Collection| {
        let here = interface.is_none() || c.interface.is_none() || c.interface == interface;
        let mut inputs = c.fields.iter().filter(|f| f.direction == Direction::Input);
        here && inputs.any(|f| f.report == report || f.report == "00")
    };
    let mut possible = collections.iter().filter(may_send).peekable();
    possible.peek().is_some() && possible.all(Collection::is_vendor)
}

/// Collects transfers as lines.
#[derive(Default)]
struct Kept {
    recording: Recording,
    start: Option<f64>,
    last: f64,
    /// The line added last, without its time, and how often it came.
    repeated: Option<(String, u32)>,
    /// For transfers that start alike: the stretch, and how many there were in it.
    alike: HashMap<String, (u64, u32)>,
}

impl Kept {
    fn add_answer(&mut self, at: f64, via: &str, interface: Option<u8>, data: &[u8]) {
        let mut data = data.to_vec();
        hide_serials(&mut data);
        self.add(at, '<', via, interface, &data);
    }

    fn add(&mut self, at: f64, way: char, via: &str, interface: Option<u8>, data: &[u8]) {
        let since = at - *self.start.get_or_insert(at);
        self.last = since;
        let on = interface.map_or("if?".into(), |i| format!("if{i}"));
        let shown = Some(hex(data)).filter(|h| !h.is_empty()).unwrap_or("-".into());
        let line = format!("{way} {via} {on} {} {shown}", data.len());
        if let Some((_, times)) = self.repeated.as_mut().filter(|(last, _)| *last == line) {
            *times += 1;
            return;
        }
        let start = &data[..data.len().min(3)];
        let stretch = (since.max(0.0) / STRETCH) as u64;
        let seen = self.alike.entry(format!("{way}{via}{on}{start:?}")).or_insert((stretch, 0));
        if seen.0 != stretch {
            *seen = (stretch, 0);
        }
        seen.1 += 1;
        if seen.1 > ALIKE {
            self.recording.thinned += 1;
            return;
        }
        if self.recording.transfers.len() >= MOST_TRANSFERS {
            self.recording.cut = true;
            return;
        }
        self.end_repeats();
        self.recording.transfers.push(format!("{:.0} {line}", since * 1000.0));
        self.repeated = Some((line, 1));
    }

    fn end_repeats(&mut self) {
        if let Some((_, times)) = self.repeated.take().filter(|(_, times)| *times > 1)
            && let Some(line) = self.recording.transfers.last_mut()
        {
            *line += &format!(" x{times}");
        }
    }

    fn finish(mut self, device: &str) -> Recording {
        self.end_repeats();
        Recording {
            device: device.into(),
            seconds: (self.last * 10.0).round() / 10.0,
            columns: COLUMNS.into(),
            ..self.recording
        }
    }
}

/// Bus and address of a device.
type Place = (u16, u16);

#[derive(Clone, Copy)]
struct OnInterface {
    number: u8,
    class: u8,
}

/// Which device is where, from the descriptors in the recording.
#[derive(Default)]
struct Bus {
    ids: BTreeMap<Place, BTreeSet<String>>,
    endpoints: HashMap<(Place, u8), OnInterface>,
}

impl Bus {
    fn learn(packets: &[Packet]) -> Self {
        let mut bus = Bus::default();
        let mut asked: HashMap<(Place, u64), u8> = HashMap::new();
        for p in packets.iter().filter(|p| p.transfer == CONTROL) {
            if !p.from_device {
                // GET_DESCRIPTOR, with the kind of descriptor in the high byte of its value.
                if p.data.len() >= 8 && p.data[..2] == [0x80, 0x06] {
                    asked.insert((p.place, p.irp), p.data[3]);
                }
                continue;
            }
            match (asked.remove(&(p.place, p.irp)), p.data.as_slice()) {
                (Some(1), [18, 1, d @ ..]) if d.len() >= 16 => {
                    let id = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]);
                    let ids = bus.ids.entry(p.place).or_default();
                    ids.insert(format!("{:04X}:{:04X}", id(6), id(8)));
                }
                (Some(2), configuration) => bus.learn_endpoints(p.place, configuration),
                _ => {}
            }
        }
        bus
    }

    fn learn_endpoints(&mut self, place: Place, mut rest: &[u8]) {
        let mut on = None;
        // Each part starts with its length and kind.
        while let [length, kind, ..] = *rest {
            let Some((part, after)) = rest.split_at_checked(length.into()) else { return };
            match (kind, part) {
                (4, [_, _, number, _, _, class, ..]) => {
                    on = Some(OnInterface { number: *number, class: *class });
                }
                (5, [_, _, endpoint, ..]) => {
                    on.map(|i| self.endpoints.insert((place, *endpoint), i));
                }
                _ => {}
            }
            if length < 2 {
                return;
            }
            rest = after;
        }
    }

    /// Where the device is. It may have moved, as after being plugged in again.
    fn find(&self, id: &str, packets: &[Packet]) -> Result<BTreeSet<Place>, String> {
        // An address that was given to several devices cannot be told apart later.
        let is_it = |ids: &BTreeSet<String>| ids.len() == 1 && ids.contains(id);
        let found: BTreeSet<Place> =
            self.ids.iter().filter(|(_, ids)| is_it(ids)).map(|(place, _)| *place).collect();
        if !found.is_empty() {
            return Ok(found);
        }
        let places: BTreeSet<Place> = packets.iter().map(|p| p.place).collect();
        match (self.ids.is_empty(), places.len()) {
            (_, 0) => Err("there is no USB traffic in this recording".into()),
            // USBPcap was told to record one device only, which the user says is this one.
            (true, 1) => Ok(places),
            (true, _) => Err(format!("the recording does not say which device is which. {AGAIN}")),
            (false, _) => {
                let seen: BTreeSet<&str> =
                    self.ids.values().flatten().map(String::as_str).collect();
                let seen = seen.into_iter().collect::<Vec<_>>().join(", ");
                Err(format!(
                    "{id} is not in this recording, only {seen}. It may be on another USBPcap \
                     interface; pick all of them in Wireshark"
                ))
            }
        }
    }
}

/// One entry of USBPcap: a request on its way to a device, or its completion.
struct Packet {
    at: f64,
    irp: u64,
    from_device: bool,
    place: Place,
    endpoint: u8,
    transfer: u8,
    data: Vec<u8>,
}

impl Packet {
    fn parse(at: f64, b: &[u8]) -> Option<Self> {
        const HEADER: usize = 27;
        let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        if b.len() < HEADER {
            return None;
        }
        let start = usize::from(u16_at(0));
        Some(Packet {
            at,
            irp: u64::from_le_bytes(b[2..10].try_into().ok()?),
            from_device: b[16] & 1 != 0,
            place: (u16_at(17), u16_at(19)),
            endpoint: b[21],
            transfer: b[22],
            data: b.get(start.max(HEADER)..)?.to_vec(),
        })
    }
}

type Frame<'a> = (f64, &'a [u8]);

/// The packets of a pcap or pcapng file, with their times in seconds.
fn frames(bytes: &[u8]) -> Result<Vec<Frame<'_>>, String> {
    match bytes.first_chunk::<4>() {
        Some([0xd4, 0xc3, 0xb2, 0xa1]) => pcap(bytes, 1e-6),
        Some([0x4d, 0x3c, 0xb2, 0xa1]) => pcap(bytes, 1e-9),
        Some([0x0a, 0x0d, 0x0d, 0x0a]) => pcapng(bytes),
        Some([0x1f, 0x8b, ..] | [0x28, 0xb5, 0x2f, 0xfd]) => {
            Err("the recording is compressed; save it again without compression".into())
        }
        _ => Err("this is not a recording from USBPcap or Wireshark".into()),
    }
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

fn not_usb() -> String {
    "this recording is not of USB traffic; pick a USBPcap interface in Wireshark".into()
}

fn pcap(bytes: &[u8], tick: f64) -> Result<Vec<Frame<'_>>, String> {
    if u32_at(bytes, 20) != Some(USBPCAP) {
        return Err(not_usb());
    }
    let (mut found, mut at) = (Vec::new(), 24);
    // The last packet may be cut short, as when the recorder is ended by force.
    while let (Some(seconds), Some(part), Some(length)) =
        (u32_at(bytes, at), u32_at(bytes, at + 4), u32_at(bytes, at + 8))
    {
        let start = at + 16;
        let Some(data) = bytes.get(start..start + length as usize) else { break };
        found.push((f64::from(seconds) + f64::from(part) * tick, data));
        at = start + length as usize;
    }
    Ok(found)
}

fn pcapng(bytes: &[u8]) -> Result<Vec<Frame<'_>>, String> {
    let (mut found, mut at) = (Vec::new(), 0);
    // For each interface, the length of a tick if it is one of USBPcap.
    let mut interfaces: Vec<Option<f64>> = Vec::new();
    while let (Some(kind), Some(length)) = (u32_at(bytes, at), u32_at(bytes, at + 4)) {
        let Some(block) = bytes.get(at..at + length as usize).filter(|b| b.len() >= 12) else {
            break;
        };
        let body = &block[8..block.len() - 4];
        match kind {
            0x0a0d_0d0a => {
                if u32_at(body, 0) != Some(0x1a2b_3c4d) {
                    return Err("this recording was not made on Windows".into());
                }
                // Interfaces are counted anew in each section.
                interfaces.clear();
            }
            1 => {
                let link = body.first_chunk::<2>().map(|v| u16::from_le_bytes(*v).into());
                interfaces
                    .push((link == Some(USBPCAP)).then(|| tick(body.get(8..).unwrap_or(&[]))));
            }
            6 => {
                let field = |i: usize| u32_at(body, i * 4);
                if let (Some(on), Some(high), Some(low), Some(size)) =
                    (field(0), field(1), field(2), field(3))
                    && let Some(Some(tick)) = interfaces.get(on as usize)
                    && let Some(data) = body.get(20..20 + size as usize)
                {
                    let ticks = u64::from(high) << 32 | u64::from(low);
                    found.push((ticks as f64 * tick, data));
                }
            }
            _ => {}
        }
        at += length as usize;
    }
    if found.is_empty() && !interfaces.iter().any(Option::is_some) {
        return Err(not_usb());
    }
    Ok(found)
}

/// The length of a tick in seconds, from an interface's options.
fn tick(mut options: &[u8]) -> f64 {
    while let [code, _, length, high, rest @ ..] = options {
        let length = usize::from(u16::from_le_bytes([*length, *high]));
        match (*code, rest.first()) {
            (0, _) => break,
            (9, Some(v)) if v & 0x80 != 0 => return 0.5f64.powi(i32::from(v & 0x7f)),
            (9, Some(v)) => return 0.1f64.powi(i32::from(*v)),
            _ => {}
        }
        options = rest.get(length.next_multiple_of(4)..).unwrap_or(&[]);
    }
    1e-6
}

#[cfg(test)]
mod tests {
    use super::*;
    use rgb_core::hardware::{Field, Next};

    fn collection(interface: u8, page: &str, input_report: &str) -> Collection {
        Collection {
            interface: Some(interface),
            usage_page: page.into(),
            usage: "0001".into(),
            input: 64,
            output: 64,
            feature: 0,
            fields: vec![Field {
                direction: Direction::Input,
                report: input_report.into(),
                usage_page: page.into(),
                usage: "0001".into(),
                bits: 8,
                count: 63,
            }],
        }
    }

    /// A keyboard: keys on interface 0, and on interface 1 both keys and the maker's own reports.
    fn keyboard() -> UsbDevice {
        UsbDevice {
            id: "1234:5678".into(),
            revision: "0100".into(),
            name: "Keyboard".into(),
            entry: None,
            next: Next::Record,
            interfaces: Vec::new(),
            collections: vec![
                collection(0, "0001", "00"),
                collection(1, "0001", "02"),
                collection(1, "FF1C", "04"),
            ],
            asked: None,
        }
    }

    /// Builds USBPcap entries, each a millisecond after the one before.
    #[derive(Default)]
    struct Tape(Vec<Vec<u8>>);

    impl Tape {
        fn add(&mut self, address: u16, from: bool, endpoint: u8, transfer: u8, data: &[u8]) {
            let stage = [if from { 3 } else { 0 }];
            let extra: &[u8] = if transfer == CONTROL { &stage } else { &[] };
            let mut b = vec![27 + extra.len() as u8, 0];
            b.extend([7; 8]);
            b.extend([0; 6]);
            b.push(from.into());
            b.extend([5, 0]);
            b.extend(address.to_le_bytes());
            b.extend([endpoint, transfer]);
            b.extend((data.len() as u32).to_le_bytes());
            b.extend(extra);
            b.extend(data);
            self.0.push(b);
        }

        fn descriptors(&mut self, address: u16, vendor: u16, product: u16) {
            self.add(address, false, 0x80, CONTROL, &[0x80, 6, 0, 1, 0, 0, 18, 0]);
            let mut d = vec![18, 1, 0, 2, 0, 0, 0, 64];
            d.extend(vendor.to_le_bytes());
            d.extend(product.to_le_bytes());
            d.extend([0, 1, 1, 2, 3, 1]);
            self.add(address, true, 0x80, CONTROL, &d);
            self.add(address, false, 0x80, CONTROL, &[0x80, 6, 0, 2, 0, 0, 255, 0]);
            let interface = |n, e| [9, 4, n, 0, 1, 3, 1, 1, 0, 7, 5, e, 3, 64, 0, 1];
            let mut c = vec![9, 2, 41, 0, 2, 1, 0, 0xa0, 50];
            c.extend(interface(0, 0x81));
            c.extend(interface(1, 0x82));
            self.add(address, true, 0x80, CONTROL, &c);
        }

        fn pcap(&self) -> Vec<u8> {
            let mut out = vec![0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0];
            out.extend([0; 8]);
            out.extend(65535u32.to_le_bytes());
            out.extend(USBPCAP.to_le_bytes());
            for (i, p) in self.0.iter().enumerate() {
                let length = p.len() as u32;
                let (seconds, part) = (i as u32 / 1000, i as u32 % 1000 * 1000);
                [seconds, part, length, length].iter().for_each(|v| out.extend(v.to_le_bytes()));
                out.extend(p);
            }
            out
        }

        fn pcapng(&self) -> Vec<u8> {
            let mut out = Vec::new();
            let mut block = |kind: u32, body: &[u8]| {
                let padded = body.len().next_multiple_of(4);
                let length = (padded as u32 + 12).to_le_bytes();
                out.extend(kind.to_le_bytes());
                out.extend(length);
                out.extend(body);
                out.resize(out.len() + padded - body.len(), 0);
                out.extend(length);
            };
            block(0x0a0d_0d0a, &[0x4d, 0x3c, 0x2b, 0x1a, 1, 0, 0, 0, 255, 255, 255, 255]);
            // Ethernet, whose packets are passed over, then USBPcap in nanoseconds.
            block(1, &[1, 0, 0, 0, 0, 0, 0, 0]);
            block(1, &[249, 0, 0, 0, 0, 0, 0, 0, 9, 0, 1, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
            for (i, p) in self.0.iter().enumerate() {
                for interface in [0u32, 1] {
                    let length = p.len() as u32;
                    let mut body = Vec::new();
                    [interface, 0, i as u32 * 1_000_000, length, length]
                        .iter()
                        .for_each(|v| body.extend(v.to_le_bytes()));
                    body.extend(p);
                    block(6, &body);
                }
            }
            out
        }
    }

    const SET_OUTPUT: [u8; 8] = [0x21, 9, 4, 2, 1, 0, 64, 0];

    fn session() -> Tape {
        let mut t = Tape::default();
        t.descriptors(3, 0x1234, 0x5678);
        t.descriptors(4, 0x9999, 0x0001);
        t.add(3, false, 0, CONTROL, &[&SET_OUTPUT[..], &[4, 1, 0xff, 0, 0]].concat());
        t.add(3, true, 0, CONTROL, &[]);
        t.add(3, true, 0x82, INTERRUPT, b"\x04\x01 260115200005\0\0");
        t
    }

    #[test]
    fn a_recording_is_reduced_to_one_device() {
        let mut t = session();
        t.add(4, false, 2, BULK, b"a file on its way to a disk");
        t.add(3, false, 3, INTERRUPT, &[4, 2, 0]);
        t.add(3, false, 3, INTERRUPT, &[4, 2, 0]);
        let expected = [
            "0 > output:04 if1 5 0401ff",
            "2 < interrupt:82 if1 17 0401202a2a2a2a2a2a2a2a2a2a2a2a",
            "4 > interrupt:03 if? 3 0402 x2",
        ];
        for file in [t.pcap(), t.pcapng()] {
            let r = parse(&file, &keyboard()).unwrap();
            assert_eq!(r.transfers, expected);
            assert_eq!((r.device.as_str(), r.private, r.thinned), ("1234:5678", 0, 0));
        }
    }

    #[test]
    fn key_presses_are_never_kept() {
        let mut t = session();
        // Keys on the interface that has only them, and on the one shared with the lighting.
        t.add(3, true, 0x81, INTERRUPT, &[0, 0, 0x04, 0, 0, 0, 0, 0]);
        t.add(3, true, 0x81, INTERRUPT, &[4, 0, 0x05, 0, 0, 0, 0, 0]);
        t.add(3, true, 0x82, INTERRUPT, &[2, 0x06, 0]);
        let r = parse(&t.pcap(), &keyboard()).unwrap();
        assert_eq!((r.transfers.len(), r.private), (2, 3));

        // Without descriptors, nothing tells the interfaces apart, so no input is kept at all.
        let bare = Tape(t.0.iter().filter(|p| p[19] == 3).skip(4).cloned().collect());
        let r = parse(&bare.pcap(), &keyboard()).unwrap();
        assert_eq!((r.transfers.len(), r.private), (1, 4));
    }

    #[test]
    fn moving_effects_are_thinned_but_later_steps_are_kept() {
        let mut t = session();
        for i in 0..2000u16 {
            let [low, high] = i.to_le_bytes();
            t.add(3, false, 3, INTERRUPT, &[4, 5, 0, low, high, 1]);
        }
        t.add(3, false, 3, INTERRUPT, &[4, 9, 9]);
        let r = parse(&t.pcap(), &keyboard()).unwrap();
        assert_eq!(r.thinned, 2000 - ALIKE);
        assert!(r.transfers.last().unwrap().ends_with("040909"));
    }

    #[test]
    fn recordings_that_cannot_help_say_why() {
        let problem = |file: &[u8]| parse(file, &keyboard()).unwrap_err();
        assert!(problem(b"hello there").contains("not a recording"));
        assert!(problem(&[0x1f, 0x8b, 8, 0]).contains("compressed"));
        assert!(problem(&Tape::default().pcap()).contains("no USB traffic"));

        let mut other = Tape::default();
        other.descriptors(4, 0x9999, 1);
        assert!(problem(&other.pcap()).contains("only 9999:0001"));

        let mut quiet = Tape::default();
        quiet.descriptors(3, 0x1234, 0x5678);
        assert!(problem(&quiet.pcap()).contains("nothing was sent"));

        let mut unnamed = Tape::default();
        unnamed.add(3, false, 3, INTERRUPT, &[4]);
        unnamed.add(4, false, 3, INTERRUPT, &[4]);
        assert!(problem(&unnamed.pcap()).contains("which device is which"));

        let mut wrong = session().pcap();
        wrong[20] = 1;
        assert!(problem(&wrong).contains("not of USB traffic"));
    }

    #[test]
    fn a_report_is_about_a_device_that_is_there() {
        let mut report = crate::mock::survey(false);
        complete(&mut report, &["1234:0001"], Some(" all keys "), None).unwrap();
        assert_eq!(report.about, ["1234:0001"]);
        assert_eq!(report.note.as_deref(), Some("all keys"));
        assert!(complete(&mut report, &["1234:0001", "1234:9999"], None, None).is_err());

        let all = report.unsupported().into_iter().map(String::from).collect::<Vec<_>>();
        assert_eq!(all, ["1234:0001", "1234:0002", "1234:0004 1234:0005"]);
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        complete(&mut report, &[&all[..], &all[..1]].concat(), None, None).unwrap();
        assert_eq!(report.about, all, "each only once");

        let file = Some(Path::new("does-not-exist.pcapng"));
        for about in [&[][..], &all] {
            assert!(complete(&mut report, about, None, file).unwrap_err().contains("which one"));
        }
        assert!(complete(&mut report, &all[2..], None, file).unwrap_err().contains("only USB"));
    }

    /// Whatever a damaged file holds, reading it ends without a panic.
    #[test]
    fn damaged_files_are_survived() {
        for file in [session().pcap(), session().pcapng()] {
            for end in 0..file.len() {
                let _ = parse(&file[..end], &keyboard());
            }
            for i in 0..file.len() {
                let mut damaged = file.clone();
                damaged[i] = 0xff;
                let _ = parse(&damaged, &keyboard());
            }
        }
    }
}
