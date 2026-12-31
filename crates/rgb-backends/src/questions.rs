//! Questions for devices without a driver, for a hardware report.
//!
//! Only kinds of controllers whose protocol is published are asked, and only what other lighting
//! software asks them each time it starts. No request here changes a color or a setting; a test
//! holds the full list. `docs/hardware/reports.md` gives the sources.

use crate::Reports;
use crate::asus_neo::{self, HEADERS};
use rgb_core::DeviceError;
use rgb_core::hardware::{Asked, Exchange, hex, hide_serials};
use rgb_devices::registry::HidId;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// HID++ 2.0, in which a device lists its own features.
    Logitech,
    /// ASUS's documented mainboard controllers.
    Aura,
    /// Boards with ASUS's controller 0B05:1CD2 that are not the known one.
    AuraNeo,
}

const AURA: [u16; 5] = [0x18f3, 0x1939, 0x19af, 0x1aa6, 0x1bed];

/// The kind of controller behind a collection with these report lengths, if it can be asked.
pub fn family(id: HidId, input: u16, output: u16) -> Option<Family> {
    let lengths = (input, output);
    match (id.vendor, id.product, id.usage_page, id.usage) {
        (0x046d, _, 0xff00, 0x0002) if lengths == (20, 20) => Some(Family::Logitech),
        (0x046d, _, 0xff43, u) if u & 0xff == 2 && lengths == (20, 20) => Some(Family::Logitech),
        (0x0b05, p, 0xff72, 0x00a1) if AURA.contains(&p) && lengths == (65, 65) => {
            Some(Family::Aura)
        }
        (0x0b05, 0x1cd2, 0xff0a, 0x0001) if lengths == (64, 64) => Some(Family::AuraNeo),
        _ => None,
    }
}

pub fn ask(family: Family, io: impl Reports) -> Asked {
    let mut talk = Talk { io, exchanges: Vec::new() };
    let (protocol, lights) = match family {
        Family::Logitech => ("logitech-hidpp", talk.logitech()),
        Family::Aura => ("asus-aura", talk.aura()),
        Family::AuraNeo => ("asus-1cd2", talk.aura_neo()),
    };
    Asked { protocol: protocol.into(), lights, exchanges: talk.exchanges }
}

const ANSWER: Duration = Duration::from_millis(500);

struct Talk<R> {
    io: R,
    exchanges: Vec<Exchange>,
}

enum Reply {
    Answer,
    Refusal(u8),
}

type Params = [u8; 16];

/// Tells our requests from those of the driver and of other programs.
const SOFTWARE: u8 = 0x0d;
/// The device itself, when it is not behind a receiver.
const DIRECT: u8 = 0xff;

impl<R: Reports> Talk<R> {
    /// Sends a request and waits for the report that `reply` recognizes, passing over others.
    fn ask(
        &mut self,
        what: String,
        request: &[u8],
        reply: impl Fn(&[u8]) -> Option<Reply>,
    ) -> Option<Vec<u8>> {
        let result = self.exchange(request, reply);
        let mut entry = Exchange { what, sent: hex(request), answer: None, problem: None };
        let answer = match result {
            Ok(answer) => {
                let mut shown = answer.clone();
                hide_serials(&mut shown);
                entry.answer = Some(hex(&shown));
                Some(answer)
            }
            Err(problem) => {
                entry.problem = Some(problem);
                None
            }
        };
        self.exchanges.push(entry);
        answer
    }

    fn exchange(
        &mut self,
        request: &[u8],
        reply: impl Fn(&[u8]) -> Option<Reply>,
    ) -> Result<Vec<u8>, String> {
        let text = |e: DeviceError| e.to_string();
        self.io.write(request).map_err(text)?;
        let deadline = Instant::now() + ANSWER;
        let mut report = [0; 65];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let length = self.io.read(&mut report, left).map_err(text)?;
            let length = length.ok_or("no answer")?.min(report.len());
            match reply(&report[..length]) {
                Some(Reply::Answer) => return Ok(report[..length].to_vec()),
                Some(Reply::Refusal(code)) => return Err(format!("refused with code {code}")),
                None if left.is_zero() => return Err("no answer".into()),
                None => {}
            }
        }
    }

    /// Adds what the last answer means.
    fn explain(&mut self, meaning: &str) {
        if let Some(last) = self.exchanges.last_mut() {
            last.what = format!("{}: {meaning}", last.what);
        }
    }

    // Logitech

    fn hidpp(
        &mut self,
        what: String,
        [device, feature, function]: [u8; 3],
        params: &[u8],
    ) -> Option<Params> {
        let mut request = [0; 20];
        request[..4].copy_from_slice(&[0x11, device, feature, function << 4 | SOFTWARE]);
        request[4..4 + params.len()].copy_from_slice(params);
        let answer = self.ask(what, &request, |r| {
            if r.len() < 6 || r[1] != device {
                None
            } else if r.len() >= 20 && r[..4] == request[..4] {
                Some(Reply::Answer)
            } else {
                // Errors repeat the feature and function they are about.
                let refused = matches!(r[2], 0xff | 0x8f) && r[3..5] == request[2..4];
                refused.then(|| Reply::Refusal(r[5]))
            }
        })?;
        answer[4..].first_chunk().copied()
    }

    fn logitech(&mut self) -> bool {
        const PING: u8 = 0x5a;
        let mut lights = false;
        // A receiver does not know this request itself, but passes it on to what is paired.
        for device in [DIRECT, 1, 2, 3, 4, 5, 6] {
            let what = match device {
                DIRECT => "protocol version".into(),
                n => format!("protocol version of paired device {n}"),
            };
            let Some(p) = self.hidpp(what, [device, 0, 1], &[0, 0, PING]) else { continue };
            self.explain(&format!("{}.{}", p[0], p[1]));
            if p[0] >= 2 {
                lights |= self.logitech_features(device);
            }
            if device == DIRECT {
                break;
            }
        }
        lights
    }

    fn logitech_features(&mut self, device: u8) -> bool {
        let Some(p) = self.hidpp("where the list of features is".into(), [device, 0, 0], &[0, 1])
        else {
            return false;
        };
        let list = p[0];
        if list == 0 {
            return false;
        }
        let Some(p) = self.hidpp("number of features".into(), [device, list, 0], &[]) else {
            return false;
        };
        let mut found = Vec::new();
        for index in 1..=p[0] {
            let Some(p) = self.hidpp(format!("feature {index}"), [device, list, 1], &[index])
            else {
                // It has gone, or to sleep.
                break;
            };
            let id = u16::from_be_bytes([p[0], p[1]]);
            let meaning = match id {
                0x0005 => ", name",
                0x8070 => ", color LED effects",
                0x8071 => ", RGB effects",
                0x8080 => ", per-key lighting",
                0x8081 => ", per-key lighting 2",
                _ => "",
            };
            self.explain(&format!("{id:04X}{meaning}"));
            found.push((index, id));
        }
        let mut lights = false;
        for (index, id) in found {
            match id {
                0x0005 => self.logitech_name(device, index),
                0x8070 => self.color_led_effects(device, index),
                0x8071 => self.rgb_effects(device, index),
                0x8081 => {
                    for part in 0..3 {
                        let what = format!("keys with a light, part {part}");
                        self.hidpp(what, [device, index, 0], &[0, 0, part]);
                    }
                }
                _ => {}
            }
            lights |= matches!(id, 0x8070 | 0x8071 | 0x8080 | 0x8081);
        }
        lights
    }

    fn logitech_name(&mut self, device: u8, feature: u8) {
        let Some(p) = self.hidpp("length of its name".into(), [device, feature, 0], &[]) else {
            return;
        };
        for at in (0..p[0].min(64)).step_by(16) {
            let what = "part of its name".into();
            let Some(p) = self.hidpp(what, [device, feature, 1], &[at]) else { return };
            let text: String = p.iter().take_while(|b| **b != 0).map(|b| char::from(*b)).collect();
            self.explain(&text);
        }
    }

    fn color_led_effects(&mut self, device: u8, feature: u8) {
        let Some(p) = self.hidpp("number of zones".into(), [device, feature, 0], &[]) else {
            return;
        };
        for zone in 0..p[0].min(16) {
            let what = format!("zone {zone}, its place and effects");
            let Some(p) = self.hidpp(what, [device, feature, 1], &[zone]) else { continue };
            self.explain(&format!("place {}, {} effects", u16::from_be_bytes([p[1], p[2]]), p[3]));
            for effect in 0..p[3].min(32) {
                let what = format!("zone {zone}, effect {effect}");
                if let Some(p) = self.hidpp(what, [device, feature, 2], &[zone, effect]) {
                    self.explain(&format!("{:04X}", u16::from_be_bytes([p[2], p[3]])));
                }
            }
        }
    }

    fn rgb_effects(&mut self, device: u8, feature: u8) {
        const ALL: u8 = 0xff;
        let ask = [device, feature, 0];
        let Some(p) = self.hidpp("number of clusters".into(), ask, &[ALL, ALL, 0]) else {
            return;
        };
        for cluster in 0..p[2].min(16) {
            let what = format!("cluster {cluster}, its place and effects");
            let Some(p) = self.hidpp(what, ask, &[cluster, ALL, 0]) else { continue };
            self.explain(&format!("place {}, {} effects", u16::from_be_bytes([p[2], p[3]]), p[4]));
            for effect in 0..p[4].min(32) {
                let what = format!("cluster {cluster}, effect {effect}");
                if let Some(p) = self.hidpp(what, ask, &[cluster, effect, 0]) {
                    self.explain(&format!("{:04X}", u16::from_be_bytes([p[2], p[3]])));
                }
            }
        }
    }

    // ASUS

    fn aura(&mut self) -> bool {
        let mut request = [0; 65];
        request[..2].copy_from_slice(&[0xec, 0x82]);
        self.ask("firmware".into(), &request, |r| {
            r.starts_with(&[0xec, 0x02]).then_some(Reply::Answer)
        })
        .into_iter()
        .for_each(|a| {
            let text = a[2..].iter().take(16).take_while(|b| **b != 0);
            self.explain(&text.map(|b| char::from(*b)).collect::<String>());
        });
        request[1] = 0xb0;
        let what = "configuration".into();
        let table =
            self.ask(what, &request, |r| r.starts_with(&[0xec, 0x30]).then_some(Reply::Answer));
        if let Some(t) = table.as_ref().and_then(|a| a.get(4..34)) {
            self.explain(&format!(
                "{} addressable headers, {} lights on the board, {} of them RGB headers",
                t[0x02], t[0x1b], t[0x1d]
            ));
        }
        table.is_some()
    }

    fn aura_neo(&mut self) -> bool {
        for header in HEADERS {
            let request = asus_neo::Report::ReadLength(header).bytes();
            let what = format!("length of header {}", header as u8 + 1);
            let answer = self.ask(what, &request, |r| {
                let is_it = r.len() >= 9 && r[..2] == [0x41, 0x83] && r[3] == header as u8;
                is_it.then_some(Reply::Answer)
            });
            if let Some(a) = answer {
                self.explain(&format!("{} LEDs", a[8]));
            }
        }
        // The outputs are read, but which lights they lead to differs between boards.
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeSet, VecDeque};
    use std::sync::{Arc, Mutex};

    type Answer = fn(&[u8]) -> Vec<Vec<u8>>;

    /// Answers as a device would, and remembers what it was sent.
    struct Fake {
        answer: Answer,
        waiting: VecDeque<Vec<u8>>,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Reports for Fake {
        fn write(&mut self, report: &[u8]) -> Result<(), DeviceError> {
            self.sent.lock().unwrap().push(report.to_vec());
            self.waiting.extend((self.answer)(report));
            Ok(())
        }

        fn read(&mut self, out: &mut [u8], _: Duration) -> Result<Option<usize>, DeviceError> {
            Ok(self.waiting.pop_front().map(|r| {
                out[..r.len()].copy_from_slice(&r);
                r.len()
            }))
        }
    }

    fn talk(family: Family, answer: Answer) -> (Asked, Vec<Vec<u8>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let asked = ask(family, Fake { answer, waiting: VecDeque::new(), sent: sent.clone() });
        let sent = sent.lock().unwrap().clone();
        (asked, sent)
    }

    const FEATURES: [u16; 5] = [0x0001, 0x0005, 0x8070, 0x8071, 0x8081];

    /// A device with every feature that is asked about, reached directly.
    fn mouse(r: &[u8]) -> Vec<Vec<u8>> {
        if r[1] != DIRECT {
            return Vec::new();
        }
        let mut a = r.to_vec();
        let p = &mut a[4..];
        match (r[2], r[3] >> 4) {
            (0, 1) => p[..2].copy_from_slice(&[4, 2]),
            (0, 0) => p[0] = 1,
            (1, 0) => p[0] = FEATURES.len() as u8,
            (1, 1) => {
                let id = FEATURES[usize::from(r[4]) - 1].to_be_bytes();
                p[..2].copy_from_slice(&id);
            }
            (2, 0) => p[0] = 4,
            (2, 1) => p[..5].copy_from_slice(b"Mice\0"),
            (3, 0) => p[0] = 2,
            (3, 1) => p[..4].copy_from_slice(&[r[4], 0, 2, 1]),
            (3, 2) => p[2..4].copy_from_slice(&[0, 1]),
            (4, 0) if r[4] == 0xff => p[2] = 1,
            (4, 0) if r[5] == 0xff => p[2..5].copy_from_slice(&[0, 3, 1]),
            (4, 0) => p[2..4].copy_from_slice(&[0, 0x0a]),
            (5, 0) => p[2] = 0xff,
            other => panic!("not a question: {other:?}"),
        }
        // Another program's answer comes first.
        let mut foreign = a.clone();
        foreign[3] = r[3] & 0xf0 | 0x0c;
        vec![foreign, a]
    }

    #[test]
    fn a_logitech_device_lists_what_it_has() {
        let (asked, sent) = talk(Family::Logitech, mouse);
        assert!(asked.lights);
        let said: Vec<&str> = asked.exchanges.iter().map(|e| e.what.as_str()).collect();
        for expected in [
            "protocol version: 4.2",
            "feature 3: 8070, color LED effects",
            "part of its name: Mice",
            "zone 1, its place and effects: place 2, 1 effects",
            "zone 0, effect 0: 0001",
            "cluster 0, effect 0: 000A",
            "keys with a light, part 2",
        ] {
            assert!(said.contains(&expected), "{expected} is missing from {said:#?}");
        }
        assert!(asked.exchanges.iter().all(|e| e.problem.is_none()));

        // The only functions that are ever called, by feature. 8070 sets with 3 and up, 8071 with 1
        // and up, and 8081 with 1 and up.
        let called: BTreeSet<(u8, u8)> = sent.iter().map(|r| (r[2], r[3] >> 4)).collect();
        let allowed = [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1), (3, 0), (3, 1), (3, 2)];
        let allowed: BTreeSet<_> = allowed.into_iter().chain([(4, 0), (5, 0)]).collect();
        assert_eq!(called, allowed);
        assert!(sent.iter().all(|r| r.len() == 20 && r[0] == 0x11));
    }

    #[test]
    fn devices_behind_a_receiver_are_found() {
        let (asked, _) = talk(Family::Logitech, |r| match r[1] {
            DIRECT => vec![vec![0x10, DIRECT, 0x8f, r[2], r[3], 1, 0]],
            2 => {
                let mut direct = r.to_vec();
                direct[1] = DIRECT;
                let back = |mut a: Vec<u8>| {
                    a[1] = 2;
                    a
                };
                mouse(&direct).into_iter().map(back).collect()
            }
            _ => Vec::new(),
        });
        assert!(asked.lights);
        assert_eq!(asked.exchanges[0].problem.as_deref(), Some("refused with code 1"));
        assert_eq!(asked.exchanges[1].problem.as_deref(), Some("no answer"));
        assert_eq!(asked.exchanges[2].what, "protocol version of paired device 2: 4.2");
    }

    #[test]
    fn aura_boards_are_only_read() {
        let (asked, sent) = talk(Family::Aura, |r| {
            let mut a = vec![0; 65];
            a[0] = 0xec;
            match r[1] {
                0x82 => {
                    a[1] = 0x02;
                    a[2..17].copy_from_slice(b"AULA3-AR42-0207");
                }
                0xb0 => {
                    a[1] = 0x30;
                    (a[4 + 0x02], a[4 + 0x1b], a[4 + 0x1d]) = (3, 5, 2);
                }
                other => panic!("not a question: {other:02x}"),
            }
            vec![a]
        });
        assert!(asked.lights);
        assert_eq!(asked.exchanges[0].what, "firmware: AULA3-AR42-0207");
        assert!(asked.exchanges[1].what.contains("3 addressable headers, 5 lights"));
        assert_eq!(sent.len(), 2);

        let (asked, sent) = talk(Family::AuraNeo, |r| {
            let mut a = r.to_vec();
            (a[1], a[8]) = (0x83, 120);
            vec![a]
        });
        assert!(!asked.lights, "a recording is still needed");
        assert_eq!(asked.exchanges[2].what, "length of header 3: 120 LEDs");
        assert!(sent.iter().all(|r| r[1] == 0x03), "only the command that reads");
    }

    #[test]
    fn silence_ends_the_questions() {
        for family in [Family::Logitech, Family::Aura, Family::AuraNeo] {
            let (asked, sent) = talk(family, |_| Vec::new());
            assert!(!asked.lights);
            assert!(sent.len() <= 7, "{family:?}");
        }
    }

    #[test]
    fn only_known_controllers_are_asked() {
        let id = |vendor, product, usage_page, usage| HidId {
            vendor,
            product,
            revision: 0,
            interface: Some(1),
            usage_page,
            usage,
            feature: 0,
        };
        assert_eq!(family(id(0x046d, 0xc33f, 0xff43, 0x0602), 20, 20), Some(Family::Logitech));
        assert_eq!(family(id(0x0b05, 0x19af, 0xff72, 0xa1), 65, 65), Some(Family::Aura));
        assert_eq!(family(id(0x0b05, 0x1cd2, 0xff0a, 1), 64, 64), Some(Family::AuraNeo));
        for (other, length) in [
            (id(0x046d, 0xc33f, 0xff43, 0x0604), 64),
            (id(0x046d, 0xc33f, 0x0001, 0x0002), 20),
            (id(0x1b1c, 0xc33f, 0xff00, 0x0002), 20),
            (id(0x0b05, 0x1866, 0xff72, 0xa1), 65),
            (id(0x0b05, 0x19af, 0xff72, 0xa1), 64),
        ] {
            assert_eq!(family(other, length, length), None, "{other:?}");
        }
    }
}
