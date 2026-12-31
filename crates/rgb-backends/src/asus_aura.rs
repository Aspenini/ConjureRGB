//! The three ARGB headers behind ASUS's documented Aura controller, on boards without lights of
//! their own.
//!
//! See `docs/hardware/asus-aura.md`. Every report this driver can send is a [`Request`]. The
//! command that saves to the controller, 0x3F, is not among them.

use crate::Reports;
use rgb_core::{Control, DeviceError, ExitAction, Rgb};
use std::time::{Duration, Instant};

/// Bytes in a report, with its id.
const LENGTH: usize = 65;
/// The most LEDs on one header.
pub const LEDS: usize = 120;
pub const HEADERS: usize = 3;
/// LEDs in one report.
const BLOCK: usize = 20;

const ID: u8 = 0xec;
/// The firmware whose numbering of channels is known.
const FIRMWARE: &str = "AULA3-AR32-";
/// More channels than any known controller has.
const CHANNELS: u8 = 16;

const ANSWER: Duration = Duration::from_millis(500);
const AFTER_GEN1: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Firmware,
    Configuration,
    /// Together these two read what a channel leads to.
    SelectChannel(u8),
    ReadChannel,
    /// Has the headers speak to ordinary ARGB lights, not to ASUS's Gen2 ones.
    Gen1,
    /// Has a channel show the colors it is sent in place of an effect.
    Direct(u8),
    /// `block` counts from 0 in steps of [`BLOCK`] LEDs. The last one shows them all.
    Colors {
        header: u8,
        block: u8,
        colors: [Rgb; BLOCK],
    },
}

impl Request {
    fn bytes(self) -> [u8; LENGTH] {
        let mut b = [0; LENGTH];
        b[0] = ID;
        match self {
            Request::Firmware => b[1] = 0x82,
            Request::Configuration => b[1] = 0xb0,
            Request::SelectChannel(channel) => b[1..3].copy_from_slice(&[0x31, channel]),
            Request::ReadChannel => b[1] = 0xb1,
            Request::Gen1 => b[1..5].copy_from_slice(&[0x52, 0x53, 0, 1]),
            Request::Direct(channel) => b[1..6].copy_from_slice(&[0x35, channel, 0, 0, 0xff]),
            Request::Colors { header, block, colors } => {
                let first = usize::from(block) * BLOCK;
                let last = if first + BLOCK >= LEDS { 0x80 } else { 0 };
                b[1..5].copy_from_slice(&[0x40, header | last, first as u8, BLOCK as u8]);
                for (led, c) in b[5..].as_chunks_mut::<3>().0.iter_mut().zip(colors) {
                    *led = [c.r, c.g, c.b];
                }
            }
        }
        b
    }
}

/// What one header has been told to show.
#[derive(Clone, Copy, Default)]
struct Strip {
    /// `None` if that is not known for certain.
    shown: Option<[Rgb; LEDS]>,
    /// LEDs the user says are attached.
    attached: usize,
    /// A header is left alone until it has LEDs.
    used: bool,
}

pub struct Headers<R> {
    io: R,
    strips: [Strip; HEADERS],
}

impl<R: Reports> Headers<R> {
    /// Checks that the controller is the known one, then has the headers show what they are sent.
    pub fn open(io: R) -> Result<Self, DeviceError> {
        let mut board = Headers { io, strips: [Strip::default(); HEADERS] };
        board.check()?;
        let channels = board.channels()?;
        board.send(Request::Gen1)?;
        // Its answer, if there is one, is not described.
        board.io.read(&mut [0; LENGTH], AFTER_GEN1)?;
        std::thread::sleep(AFTER_GEN1);
        for channel in channels {
            board.send(Request::Direct(channel))?;
        }
        Ok(board)
    }

    fn send(&mut self, request: Request) -> Result<(), DeviceError> {
        self.io.write(&request.bytes())
    }

    /// The next report that starts with `start`, passing over others.
    fn answer(&mut self, start: &[u8]) -> Result<Option<[u8; LENGTH]>, DeviceError> {
        let deadline = Instant::now() + ANSWER;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut report = [0; LENGTH];
            if self.io.read(&mut report, left)?.is_none() {
                return Ok(None);
            }
            if report.starts_with(start) {
                return Ok(Some(report));
            }
            if left.is_zero() {
                return Ok(None);
            }
        }
    }

    fn check(&mut self) -> Result<(), DeviceError> {
        let silent = || DeviceError::Unexpected("it did not answer during setup".into());
        self.send(Request::Firmware)?;
        let answer = self.answer(&[ID, 0x02])?.ok_or_else(silent)?;
        let text = answer[2..18].iter().take_while(|b| **b != 0);
        let firmware: String = text.map(|b| char::from(*b)).collect();
        if !firmware.starts_with(FIRMWARE) {
            return Err(DeviceError::Unexpected(format!("its firmware is {firmware:?}")));
        }
        self.send(Request::Configuration)?;
        let answer = self.answer(&[ID, 0x30])?.ok_or_else(silent)?;
        let table = &answer[4..];
        match (usize::from(table[0x02]), table[0x1b]) {
            (HEADERS, 0) => Ok(()),
            (headers, onboard) => Err(DeviceError::Unexpected(format!(
                "it has {headers} headers and {onboard} lights on the board"
            ))),
        }
    }

    /// The effect channel of each header, as the controller lists them.
    fn channels(&mut self) -> Result<[u8; HEADERS], DeviceError> {
        let mut found = [None; HEADERS];
        for channel in 0..CHANNELS {
            self.send(Request::SelectChannel(channel))?;
            self.send(Request::ReadChannel)?;
            let kind = self.answer(&[ID, 0x31, channel])?.map_or(0, |a| a[3]);
            if kind == 0 {
                if channel == 0 {
                    // This firmware counts the headers from 0 where it does not say.
                    return Ok([0, 1, 2]);
                }
                break;
            }
            if kind & 0xf0 == 0x20
                && let Some(header) = found.get_mut(usize::from(kind & 0x0f))
            {
                *header = Some(channel);
            }
        }
        match found {
            [Some(a), Some(b), Some(c)] => Ok([a, b, c]),
            _ => Err(DeviceError::Unexpected("it does not list all three headers".into())),
        }
    }

    /// Lights the attached LEDs and keeps the rest of the header dark.
    fn show(&mut self, header: usize, colors: &[Rgb]) -> Result<(), DeviceError> {
        let strip = &mut self.strips[header];
        strip.attached = colors.len().min(LEDS);
        strip.used |= strip.attached > 0;
        let mut leds = [Rgb::BLACK; LEDS];
        leds[..strip.attached].copy_from_slice(&colors[..strip.attached]);
        if !strip.used || strip.shown == Some(leds) {
            return Ok(());
        }
        // Unknown until the whole header has them.
        strip.shown = None;
        for (block, colors) in leds.as_chunks::<BLOCK>().0.iter().enumerate() {
            let (header, block) = (header as u8, block as u8);
            self.send(Request::Colors { header, block, colors: *colors })?;
        }
        self.strips[header].shown = Some(leds);
        Ok(())
    }

    fn fill(&mut self, color: Rgb) -> Result<(), DeviceError> {
        (0..HEADERS).try_for_each(|h| self.show(h, &[color; LEDS][..self.strips[h].attached]))
    }
}

impl<R: Reports> Control for Headers<R> {
    /// The zones are the headers.
    fn apply(&mut self, colors: &[Rgb], zones: &[usize]) -> Result<(), DeviceError> {
        let mut rest = colors;
        for (header, count) in zones.iter().take(HEADERS).enumerate() {
            let (part, after) = rest.split_at((*count).min(rest.len()));
            rest = after;
            self.show(header, part)?;
        }
        Ok(())
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        match action {
            ExitAction::TurnOff => self.fill(Rgb::BLACK),
            ExitAction::StaticColor { color } => self.fill(color),
            // What the headers showed before cannot be read.
            ExitAction::KeepLast
            | ExitAction::Rainbow
            | ExitAction::Release
            | ExitAction::RestorePrevious => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};

    const UNTOUCHED: [u8; 3] = [9, 9, 9];
    const DARK: [u8; 3] = [0; 3];
    const RED: Rgb = Rgb::new(255, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    /// The controller as published sources describe it. It works on bytes alone.
    struct Controller {
        packets: Vec<Vec<u8>>,
        answers: VecDeque<[u8; 65]>,
        firmware: [u8; 65],
        configuration: [u8; 65],
        /// The type of each effect channel.
        channels: Vec<u8>,
        selected: u8,
        direct: Vec<u8>,
        headers: [[[u8; 3]; 120]; 3],
        /// Packets it takes before the cable is pulled.
        room: usize,
    }

    #[derive(Clone)]
    struct Simulated(Arc<Mutex<Controller>>);

    fn from_hex(text: &str) -> [u8; 65] {
        let mut packet = [0; 65];
        for (byte, digits) in packet.iter_mut().zip(text.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap();
        }
        packet
    }

    impl Simulated {
        fn new(channels: &[u8]) -> Self {
            Simulated(Arc::new(Mutex::new(Controller {
                packets: Vec::new(),
                answers: VecDeque::new(),
                // What a real B860M MAX GAMING AX answered, from its hardware report.
                firmware: from_hex("ec0241554c41332d415233322d30333039"),
                configuration: from_hex(
                    "ec3000001e9f03010000783c00010000783c00010000783c0000000000000000030301f4",
                ),
                channels: channels.into(),
                selected: 0,
                direct: Vec::new(),
                headers: [[UNTOUCHED; 120]; 3],
                room: usize::MAX,
            })))
        }

        fn get(&self) -> MutexGuard<'_, Controller> {
            self.0.lock().unwrap()
        }

        fn open(&self) -> Result<Headers<Simulated>, DeviceError> {
            Headers::open(self.clone())
        }

        fn sent(&self) -> Vec<Vec<u8>> {
            std::mem::take(&mut self.get().packets)
        }
    }

    impl Reports for Simulated {
        fn write(&mut self, p: &[u8]) -> Result<(), DeviceError> {
            let mut c = self.get();
            if c.packets.len() == c.room {
                return Err(DeviceError::Gone);
            }
            c.packets.push(p.to_vec());
            assert_eq!((p.len(), p[0]), (65, 0xec));
            match p[1] {
                0x82 => {
                    let answer = c.firmware;
                    c.answers.push_back(answer);
                }
                0xb0 => {
                    let answer = c.configuration;
                    c.answers.push_back(answer);
                }
                0x31 => c.selected = p[2],
                0xb1 if !c.channels.is_empty() => {
                    let kind = c.channels.get(usize::from(c.selected)).copied().unwrap_or(0);
                    let mut answer = [0; 65];
                    answer[..6].copy_from_slice(&[0xec, 0x31, c.selected, kind, 0, 120]);
                    c.answers.push_back(answer);
                }
                0xb1 => {}
                0x52 => assert_eq!(p[2..6], [0x53, 0, 1, 0]),
                0x35 => {
                    assert_eq!(p[3..6], [0, 0, 0xff], "no effect, and nothing for shutdown");
                    c.direct.push(p[2]);
                }
                0x40 => {
                    assert_eq!(c.direct.len(), 3, "too early");
                    let (first, count) = (usize::from(p[3]), usize::from(p[4]));
                    assert_eq!(p[2] & 0x80 != 0, first + count == 120, "only the last one shows");
                    for i in 0..count {
                        let color = [p[5 + i * 3], p[6 + i * 3], p[7 + i * 3]];
                        c.headers[usize::from(p[2] & 0x0f)][first + i] = color;
                    }
                }
                other => panic!("command {other:#04x} must never be sent"),
            }
            Ok(())
        }

        fn read(&mut self, out: &mut [u8], _: Duration) -> Result<Option<usize>, DeviceError> {
            Ok(self.get().answers.pop_front().map(|a| {
                out.copy_from_slice(&a);
                a.len()
            }))
        }
    }

    #[test]
    fn channels_are_those_the_controller_lists() {
        for (listed, expected) in [
            (&[0x20, 0x21, 0x22][..], [0, 1, 2]),
            // As firmware AULA3-AR32-0304 lists them.
            (&[0x10, 0x10, 0x10, 0x20, 0x21, 0x22], [3, 4, 5]),
            (&[], [0, 1, 2]),
        ] {
            let board = Simulated::new(listed);
            board.open().unwrap();
            let c = board.get();
            assert_eq!(c.direct, expected, "{listed:x?}");
            assert!(c.headers.iter().flatten().all(|led| *led == UNTOUCHED));
        }
    }

    #[test]
    fn another_controller_is_only_read() {
        let refused = |change: fn(&mut Controller)| {
            let board = Simulated::new(&[0x20, 0x21, 0x22]);
            change(&mut board.get());
            assert!(matches!(board.open(), Err(DeviceError::Unexpected(_))));
            let reads = [0x82, 0xb0, 0x31, 0xb1];
            assert!(board.sent().iter().all(|p| reads.contains(&p[1])));
        };
        refused(|c| c.firmware[2..17].copy_from_slice(b"AULA3-AR42-0207"));
        refused(|c| c.firmware[1] = 0);
        refused(|c| c.configuration[4 + 0x02] = 2);
        refused(|c| c.configuration[4 + 0x1b] = 5);
        refused(|c| c.channels = vec![0x20, 0x21]);
    }

    #[test]
    fn answers_to_other_programs_are_passed_over() {
        let board = Simulated::new(&[0x20, 0x21, 0x22]);
        board.get().answers.push_back(from_hex("ec30000001"));
        board.open().unwrap();
    }

    #[test]
    fn each_zone_reaches_its_own_leds() {
        let board = Simulated::new(&[0x20, 0x21, 0x22]);
        let mut control = board.open().unwrap();
        let fans: Vec<Rgb> = (0..120).map(|i| Rgb::new(i, 255 - i, i / 2)).collect();
        control.apply(&[&fans[..], &[RED, BLUE]].concat(), &[120, 0, 2]).unwrap();
        let c = board.get();
        for (led, wanted) in c.headers[0].iter().zip(&fans) {
            assert_eq!(*led, [wanted.r, wanted.g, wanted.b]);
        }
        assert!(c.headers[1].iter().all(|led| *led == UNTOUCHED), "nothing is attached to it");
        assert_eq!(c.headers[2][..2], [[255, 0, 0], [0, 0, 255]]);
        assert!(c.headers[2][2..].iter().all(|led| *led == DARK));
    }

    #[test]
    fn only_what_changed_is_sent_and_a_header_always_whole() {
        let board = Simulated::new(&[0x20, 0x21, 0x22]);
        let mut control = board.open().unwrap();
        let mut packets = |colors: &[Rgb], zones: &[usize]| {
            board.sent();
            control.apply(colors, zones).unwrap();
            board.sent().len()
        };
        assert_eq!(packets(&[RED; 3], &[2, 0, 1]), 12);
        assert_eq!(packets(&[RED; 3], &[2, 0, 1]), 0, "nothing changed");
        assert_eq!(packets(&[RED, BLUE, RED], &[2, 0, 1]), 6, "one LED of one header");
        assert_eq!(packets(&[RED], &[0, 0, 1]), 6, "a header without LEDs goes dark");
        assert_eq!(packets(&[RED; 200], &[1, 1, 2, 196]), 18, "zones it does not have");
    }

    #[test]
    fn each_ending_does_what_it_says() {
        let end = |action| {
            let board = Simulated::new(&[0x20, 0x21, 0x22]);
            let mut control = board.open().unwrap();
            control.apply(&[RED; 3], &[3, 0, 0]).unwrap();
            board.sent();
            control.finish(action).unwrap();
            let c = board.get();
            assert!(c.headers[0][3..].iter().all(|led| *led == DARK));
            assert!(c.headers[1..].iter().flatten().all(|led| *led == UNTOUCHED));
            (c.headers[0][2], c.packets.len())
        };
        assert_eq!(end(ExitAction::TurnOff), (DARK, 6));
        assert_eq!(end(ExitAction::StaticColor { color: BLUE }), ([0, 0, 255], 6));
        assert_eq!(end(ExitAction::KeepLast), ([255, 0, 0], 0));
    }

    #[test]
    fn a_header_that_was_only_partly_sent_is_sent_again() {
        let board = Simulated::new(&[0x20, 0x21, 0x22]);
        let mut control = board.open().unwrap();
        board.sent();
        board.get().room = 3;
        assert_eq!(control.apply(&[RED], &[1]), Err(DeviceError::Gone));
        board.get().room = usize::MAX;
        board.sent();
        control.apply(&[RED], &[1]).unwrap();
        assert_eq!(board.sent().len(), 6);
    }
}
