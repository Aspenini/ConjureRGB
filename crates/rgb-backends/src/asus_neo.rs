//! The logo and the three ARGB headers of the ROG Strix B850-F Gaming WiFi7 Neo.
//!
//! See `docs/hardware/asus-aura.md`. Every report this driver can send is a [`Report`], and the
//! board's own software sends each kind too. The commands that change the controller's settings
//! are not among them.

use rgb_core::{Control, DeviceError, ExitAction, Rgb};
use std::time::Duration;

/// Bytes in a report, with its id.
pub const LENGTH: usize = 64;
/// LEDs on a header, whatever is attached. The controller cannot tell how many there are.
pub const LEDS: usize = 120;
/// LEDs in one report.
pub const BLOCK: usize = 15;
const BLOCKS: usize = LEDS / BLOCK;

const ID: u8 = 0x41;
const READ: u8 = 0x03;
const SET_LENGTH: u8 = 0x04;
const COLORS: u8 = 0x05;
const ACTIVATE: u8 = 0x21;
/// Added to a command in the answer to it.
const ANSWER: u8 = 0x80;

/// The board's software leaves this much time between reports.
pub const PACE: Duration = Duration::from_millis(3);
const AFTER_PREPARE: Duration = Duration::from_millis(10);
/// As long as the board's software waits. It sends colors 20 ms after activating.
const BEFORE_ACTIVATE: Duration = Duration::from_millis(2650);
const AFTER_ACTIVATE: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Header {
    One,
    Two,
    Three,
}

/// The board has two lights of its own, and its software can color them separately. Which part of
/// the logo each one lights is not known, so both always get the same color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Onboard {
    First,
    Second,
}

pub(crate) const HEADERS: [Header; 3] = [Header::One, Header::Two, Header::Three];
const ONBOARD: [Onboard; 2] = [Onboard::First, Onboard::Second];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// Comes before the first color, once for each output.
    PrepareHeader(Header),
    PrepareOnboard(Onboard),
    /// Sets a header to [`LEDS`], which is what the controller starts with.
    SetLength(Header),
    ReadLength(Header),
    /// Follows the preparation and switches the board's own lights on. Without it the logo ignores
    /// colors.
    Activate,
    OnboardColor(Onboard, Rgb),
    /// `block` counts from 0 in steps of [`BLOCK`] LEDs.
    HeaderColors {
        header: Header,
        block: u8,
        colors: [Rgb; BLOCK],
    },
}

impl Report {
    pub fn bytes(self) -> [u8; LENGTH] {
        let mut b = [0; LENGTH];
        b[0] = ID;
        match self {
            Report::PrepareHeader(h) => (b[1], b[4], b[8]) = (COLORS, h as u8, 1),
            Report::PrepareOnboard(o) => (b[1], b[2], b[6], b[8]) = (COLORS, 1, o as u8, 1),
            Report::SetLength(h) => (b[1], b[2], b[4]) = (SET_LENGTH, h as u8, LEDS as u8),
            Report::ReadLength(h) => (b[1], b[2], b[3]) = (READ, 1, h as u8),
            Report::Activate => (b[1], b[3]) = (ACTIVATE, 1),
            Report::OnboardColor(o, c) => {
                (b[1], b[2], b[6], b[16]) = (COLORS, 1, o as u8, 1);
                b[18..21].copy_from_slice(&[c.g, c.r, c.b]);
            }
            Report::HeaderColors { header, block, colors } => {
                (b[1], b[4]) = (COLORS, header as u8);
                b[14] = block.min(BLOCKS as u8 - 1) * BLOCK as u8;
                b[16] = BLOCK as u8;
                for (led, c) in b[18..].as_chunks_mut::<3>().0.iter_mut().zip(colors) {
                    *led = [c.g, c.r, c.b];
                }
            }
        }
        b
    }

    /// What the controller answers when all is well. It is silent about the other reports.
    pub fn answer(self) -> Option<[u8; LENGTH]> {
        let mut b = self.bytes();
        match self {
            Report::SetLength(_) => {}
            Report::ReadLength(_) => (b[4], b[8]) = (1, LEDS as u8),
            _ => return None,
        }
        b[1] |= ANSWER;
        Some(b)
    }
}

/// A connection to the lighting controller, which keeps [`PACE`] between reports.
pub trait Port: Send {
    fn send(&mut self, report: Report) -> Result<(), DeviceError>;
    /// The next answer, or `None` if there is none for a while.
    fn receive(&mut self) -> Result<Option<[u8; LENGTH]>, DeviceError>;
}

/// What one header has been told to show.
#[derive(Clone)]
struct Strip {
    /// `None` if that is not known for certain.
    shown: Option<[Rgb; LEDS]>,
    /// LEDs the user says are attached.
    attached: usize,
    /// A header is left alone until it has LEDs.
    used: bool,
}

pub struct Board<P> {
    port: P,
    logo: Option<Rgb>,
    strips: [Strip; 3],
}

impl<P: Port> Board<P> {
    /// Sets the outputs up as the board's own software does. Takes about three seconds.
    pub fn open(port: P) -> Result<Self, DeviceError> {
        Self::open_with(port, std::thread::sleep)
    }

    fn open_with(port: P, wait: impl Fn(Duration)) -> Result<Self, DeviceError> {
        let strip = Strip { shown: None, attached: 0, used: false };
        let mut board = Board { port, logo: None, strips: [strip.clone(), strip.clone(), strip] };
        for header in HEADERS {
            board.port.send(Report::PrepareHeader(header))?;
            wait(AFTER_PREPARE);
            if header == Header::One {
                for output in ONBOARD {
                    board.port.send(Report::PrepareOnboard(output))?;
                    wait(AFTER_PREPARE);
                }
            }
            board.ask(Report::SetLength(header))?;
            board.ask(Report::ReadLength(header))?;
        }
        wait(BEFORE_ACTIVATE);
        board.port.send(Report::Activate)?;
        wait(AFTER_ACTIVATE);
        Ok(board)
    }

    /// Sends a report and requires the answer the board is known to give.
    fn ask(&mut self, report: Report) -> Result<(), DeviceError> {
        self.port.send(report)?;
        match self.port.receive()? {
            answer if answer == report.answer() => Ok(()),
            None => Err(DeviceError::Unexpected("it did not answer during setup".into())),
            Some(a) => Err(DeviceError::Unexpected(format!(
                "{:02x?} during setup; another program may be controlling it",
                &a[..9]
            ))),
        }
    }

    fn show_logo(&mut self, color: Rgb) -> Result<(), DeviceError> {
        if self.logo == Some(color) {
            return Ok(());
        }
        // Unknown until both outputs have it.
        self.logo = None;
        for output in ONBOARD {
            self.port.send(Report::OnboardColor(output, color))?;
        }
        self.logo = Some(color);
        Ok(())
    }

    /// Lights the attached LEDs and keeps the rest of the header dark.
    fn show_header(&mut self, header: Header, colors: &[Rgb]) -> Result<(), DeviceError> {
        let strip = &mut self.strips[header as usize];
        strip.attached = colors.len().min(LEDS);
        strip.used |= strip.attached > 0;
        let mut leds = [Rgb::BLACK; LEDS];
        leds[..strip.attached].copy_from_slice(&colors[..strip.attached]);
        if !strip.used || strip.shown == Some(leds) {
            return Ok(());
        }
        // Always the whole header, as the board's software does.
        strip.shown = None;
        for (block, colors) in leds.as_chunks::<BLOCK>().0.iter().enumerate() {
            let report = Report::HeaderColors { header, block: block as u8, colors: *colors };
            self.port.send(report)?;
        }
        self.strips[header as usize].shown = Some(leds);
        Ok(())
    }

    fn fill(&mut self, color: Rgb) -> Result<(), DeviceError> {
        self.show_logo(color)?;
        for header in HEADERS {
            let attached = self.strips[header as usize].attached;
            self.show_header(header, &[color; LEDS][..attached])?;
        }
        Ok(())
    }

    /// A still of the rainbow that ASUS's software moves along the LEDs by default, in which the
    /// colors repeat every 22 LEDs.
    fn show_rainbow(&mut self) -> Result<(), DeviceError> {
        const REPEAT: usize = 22;
        // Starts at blue, so that a logo of one color is not red.
        let colors: [Rgb; LEDS] =
            std::array::from_fn(|i| hue(240.0 + (i * 360) as f32 / REPEAT as f32));
        self.show_logo(colors[0])?;
        for header in HEADERS {
            let attached = self.strips[header as usize].attached;
            self.show_header(header, &colors[..attached])?;
        }
        Ok(())
    }
}

/// The full color at an angle on the color wheel.
fn hue(degrees: f32) -> Rgb {
    // How close the angle is to where a channel is strongest, going around either way.
    let part = |strongest: f32| {
        let away = (degrees - strongest).rem_euclid(360.0);
        ((2.0 - away.min(360.0 - away) / 60.0).clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Rgb::new(part(0.0), part(120.0), part(240.0))
}

impl<P: Port> Control for Board<P> {
    /// The zones are those of the registry: the logo, then the headers.
    fn apply(&mut self, colors: &[Rgb], zones: &[usize]) -> Result<(), DeviceError> {
        let mut rest = colors;
        let mut parts = zones.iter().map(|n| {
            let (part, after) = rest.split_at((*n).min(rest.len()));
            rest = after;
            part
        });
        if let Some(color) = parts.next().and_then(|logo| logo.first()) {
            self.show_logo(*color)?;
        }
        HEADERS.into_iter().zip(parts).try_for_each(|(header, part)| self.show_header(header, part))
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        match action {
            ExitAction::TurnOff => self.fill(Rgb::BLACK),
            ExitAction::StaticColor { color } => self.fill(color),
            ExitAction::Rainbow => self.show_rainbow(),
            // How to hand the lights back to the board's own effect is not known.
            ExitAction::KeepLast | ExitAction::Release | ExitAction::RestorePrevious => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex, MutexGuard};

    /// The controller as the recordings show it. It works on bytes alone, so a mistake in how
    /// reports are made is not repeated here.
    struct Controller {
        packets: Vec<[u8; 64]>,
        answers: VecDeque<[u8; 64]>,
        prepared: Vec<[u8; 3]>,
        on: bool,
        logo: [[u8; 3]; 2],
        headers: [[[u8; 3]; 120]; 3],
        /// Packets it takes before the cable is pulled.
        room: usize,
        length: u8,
        silent: bool,
    }

    #[derive(Clone)]
    struct Simulated(Arc<Mutex<Controller>>);

    /// Something no color test uses, to tell an LED that was never written.
    const UNTOUCHED: [u8; 3] = [9, 9, 9];

    impl Simulated {
        fn new() -> Self {
            Simulated(Arc::new(Mutex::new(Controller {
                packets: Vec::new(),
                answers: VecDeque::new(),
                prepared: Vec::new(),
                on: false,
                logo: [UNTOUCHED; 2],
                headers: [[UNTOUCHED; 120]; 3],
                room: usize::MAX,
                length: 120,
                silent: false,
            })))
        }

        fn get(&self) -> MutexGuard<'_, Controller> {
            self.0.lock().unwrap()
        }

        fn open(&self) -> Result<Board<Simulated>, DeviceError> {
            Board::open_with(self.clone(), |_| {})
        }

        /// Packets since the last call.
        fn sent(&self) -> Vec<[u8; 64]> {
            std::mem::take(&mut self.get().packets)
        }
    }

    impl Port for Simulated {
        fn send(&mut self, report: Report) -> Result<(), DeviceError> {
            let p = report.bytes();
            let mut c = self.get();
            if c.packets.len() == c.room {
                return Err(DeviceError::Gone);
            }
            c.packets.push(p);
            assert_eq!(p[0], 0x41);
            match p[1] {
                0x03 => {
                    assert_eq!(p[2], 1);
                    let length = c.length;
                    let mut a = [0; 64];
                    a[..9].copy_from_slice(&[0x41, 0x83, 1, p[3], 1, 0, 0, 0, length]);
                    c.answers.push_back(a);
                }
                0x04 => {
                    let mut a = p;
                    a[1] = 0x84;
                    c.answers.push_back(a);
                }
                0x05 if p[8] == 1 => {
                    assert!(p[9..].iter().all(|b| *b == 0));
                    c.prepared.push([p[2], p[4], p[6]]);
                }
                0x05 => {
                    assert!(c.on && c.prepared.contains(&[p[2], p[4], p[6]]), "too early: {p:?}");
                    let (first, count) = (usize::from(p[14]), usize::from(p[16]));
                    assert!(p[15] == 0 && p[17] == 0 && count <= 15);
                    for i in 0..count {
                        let [g, r, b] = [p[18 + i * 3], p[19 + i * 3], p[20 + i * 3]];
                        match p[2] {
                            0 => c.headers[usize::from(p[4])][first + i] = [r, g, b],
                            1 => c.logo[usize::from(p[6])] = [r, g, b],
                            other => panic!("no such output {other}"),
                        }
                    }
                }
                0x21 => c.on = p[3] == 1,
                other => panic!("command {other:#04x} must never be sent"),
            }
            Ok(())
        }

        fn receive(&mut self) -> Result<Option<[u8; 64]>, DeviceError> {
            let mut c = self.get();
            Ok(c.answers.pop_front().filter(|_| !c.silent))
        }
    }

    const RED: Rgb = Rgb::new(255, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 255, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);
    const DARK: [u8; 3] = [0; 3];

    fn from_hex(text: &str) -> [u8; 64] {
        let mut packet = [0; 64];
        for (byte, digits) in packet.iter_mut().zip(text.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap();
        }
        packet
    }

    #[test]
    fn setup_is_the_one_recorded_from_the_boards_own_software() {
        let recorded = [
            "410500000000000001",
            "410501000000000001",
            "410501000000010001",
            "4104000078",
            "41030100",
            "410500000100000001",
            "4104010078",
            "41030101",
            "410500000200000001",
            "4104020078",
            "41030102",
            "41210001",
        ];
        let (board, waits) = (Simulated::new(), RefCell::new(Vec::new()));
        let wait =
            |t: Duration| waits.borrow_mut().push((board.get().packets.len(), t.as_millis()));
        Board::open_with(board.clone(), wait).unwrap();
        assert_eq!(board.sent(), recorded.map(from_hex));
        let expected = [(1, 10), (2, 10), (3, 10), (6, 10), (9, 10), (11, 2650), (12, 200)];
        assert_eq!(waits.into_inner(), expected);
        let c = board.get();
        assert!(c.answers.is_empty());
        assert_eq!(c.logo, [UNTOUCHED; 2], "setup shows nothing yet");
    }

    #[test]
    fn colors_are_those_recorded_from_the_boards_own_software() {
        let logo = Report::OnboardColor(Onboard::Second, RED).bytes();
        assert_eq!(logo, from_hex("41050100000001000000000000000000010000ff00"));
        let colors = [GREEN; BLOCK];
        let last = Report::HeaderColors { header: Header::Three, block: 7, colors }.bytes();
        let start = "410500000200000000000000000069000f00";
        assert_eq!(last, from_hex(&(start.to_string() + &"ff0000".repeat(15))));
    }

    #[test]
    fn each_zone_reaches_its_own_leds() {
        let board = Simulated::new();
        let mut control = board.open().unwrap();
        // The fans and the light bar of the PC this was tried on.
        let fans: Vec<Rgb> = (1..=12).map(|i| Rgb::new(i, 100 + i, 200 + i)).collect();
        let bar: Vec<Rgb> = (1..=7).map(|i| Rgb::new(50 + i, 0, i)).collect();
        let colors = [&[BLUE], &fans[..], &bar[..]].concat();
        control.apply(&colors, &[1, 12, 0, 7]).unwrap();
        let c = board.get();
        assert_eq!(c.logo, [[0, 0, 255]; 2]);
        let raw = |colors: &[Rgb]| colors.iter().map(|c| [c.r, c.g, c.b]).collect::<Vec<_>>();
        assert_eq!(c.headers[0][..12], raw(&fans));
        assert_eq!(c.headers[2][..7], raw(&bar));
        assert!(c.headers[0][12..].iter().chain(&c.headers[2][7..]).all(|led| *led == DARK));
        assert!(c.headers[1].iter().all(|led| *led == UNTOUCHED), "nothing is attached to it");
    }

    #[test]
    fn a_full_header_has_every_led_in_place() {
        let board = Simulated::new();
        let mut control = board.open().unwrap();
        let colors: Vec<Rgb> = (0..=120).map(|i| Rgb::new(i, 255 - i, i / 2)).collect();
        control.apply(&colors, &[1, 0, 120, 0]).unwrap();
        for (i, led) in board.get().headers[1].iter().enumerate() {
            let c = colors[i + 1];
            assert_eq!(*led, [c.r, c.g, c.b], "LED {i}");
        }
    }

    #[test]
    fn only_what_changed_is_sent_and_a_header_always_whole() {
        let board = Simulated::new();
        let mut control = board.open().unwrap();
        let mut packets = |colors: &[Rgb], zones: &[usize]| {
            board.sent();
            control.apply(colors, zones).unwrap();
            board.sent().len()
        };
        assert_eq!(packets(&[RED; 3], &[1, 2, 0, 0]), 2 + 8);
        assert_eq!(packets(&[RED; 3], &[1, 2, 0, 0]), 0, "nothing changed");
        assert_eq!(packets(&[RED, RED, BLUE], &[1, 2, 0, 0]), 8, "one LED of the header");
        assert_eq!(packets(&[BLUE, RED, BLUE], &[1, 2, 0, 0]), 2, "the logo");
        assert_eq!(packets(&[BLUE], &[1, 0, 0, 0]), 8, "a header without LEDs goes dark");
        assert_eq!(packets(&[BLUE], &[1, 0, 0, 0]), 0);
        assert!(board.get().headers[0].iter().all(|led| *led == DARK));
    }

    #[test]
    fn each_ending_does_what_it_says() {
        let end = |action| {
            let board = Simulated::new();
            let mut control = board.open().unwrap();
            control.apply(&[RED; 4], &[1, 3, 0, 0]).unwrap();
            board.sent();
            control.finish(action).unwrap();
            let c = board.get();
            assert!(c.headers[0][3..].iter().all(|led| *led == DARK));
            assert!(c.headers[1..].iter().flatten().all(|led| *led == UNTOUCHED));
            (c.logo[0], c.headers[0][2], c.packets.len())
        };
        assert_eq!(end(ExitAction::TurnOff), (DARK, DARK, 10));
        let blue = [0, 0, 255];
        assert_eq!(end(ExitAction::StaticColor { color: BLUE }), (blue, blue, 10));
        for nothing in [ExitAction::KeepLast, ExitAction::Release, ExitAction::RestorePrevious] {
            assert_eq!(end(nothing), ([255, 0, 0], [255, 0, 0], 0));
        }
    }

    #[test]
    fn the_still_rainbow_is_the_one_asus_moves() {
        // Colors next to each other in the recording of the software's default.
        for (degrees, seen) in [(0.0, "#ff0000"), (60.0, "#ffff00"), (120.0, "#00ff00")] {
            assert_eq!(hue(degrees).to_string(), seen);
        }
        for (degrees, seen) in [(180.0, "#00ffff"), (240.0, "#0000ff"), (300.0, "#ff00ff")] {
            assert_eq!(hue(degrees).to_string(), seen);
        }
        let recorded =
            ["#9aff00", "#55ff00", "#0fff00", "#00ff36", "#00ff7c", "#00ffc2", "#00f7ff"];
        for (i, seen) in recorded.iter().enumerate() {
            let (ours, seen) = (hue(83.8 + i as f32 * 360.0 / 22.0), seen.parse::<Rgb>().unwrap());
            for (a, b) in [(ours.r, seen.r), (ours.g, seen.g), (ours.b, seen.b)] {
                assert!(a.abs_diff(b) <= 2, "LED {i}: {ours} is not {seen}");
            }
        }

        let board = Simulated::new();
        let mut control = board.open().unwrap();
        control.apply(&[RED; 20], &[1, 12, 0, 7]).unwrap();
        control.finish(ExitAction::Rainbow).unwrap();
        let c = board.get();
        assert_eq!(c.logo, [[0, 0, 255]; 2]);
        assert_eq!(c.headers[0][..7], c.headers[2][..7]);
        assert!(c.headers[0][..12].windows(2).all(|w| w[0] != w[1] && w[0] != DARK));
        assert!(c.headers[0][12..].iter().chain(&c.headers[2][7..]).all(|led| *led == DARK));
        assert!(c.headers[1].iter().all(|led| *led == UNTOUCHED), "nothing is attached there");
    }

    #[test]
    fn a_wrong_or_missing_answer_stops_setup() {
        let wrong = Simulated::new();
        wrong.get().length = 60;
        assert!(matches!(wrong.open(), Err(DeviceError::Unexpected(_))));
        assert_eq!(wrong.sent().len(), 5, "nothing follows the wrong answer");

        let silent = Simulated::new();
        silent.get().silent = true;
        assert!(matches!(silent.open(), Err(DeviceError::Unexpected(_))));
        assert_eq!(silent.sent().len(), 4);

        // An answer to someone else's command.
        let shared = Simulated::new();
        shared.get().answers.push_back(from_hex("41a4010001"));
        assert!(matches!(shared.open(), Err(DeviceError::Unexpected(_))));
        assert_eq!(shared.sent().len(), 4);
    }

    #[test]
    fn a_failure_at_any_point_stops_the_sequence() {
        for room in 0..12 {
            let board = Simulated::new();
            board.get().room = room;
            assert_eq!(board.open().err(), Some(DeviceError::Gone));
            assert_eq!(board.sent().len(), room);
        }
        // Setup, the logo and one header are 22 reports.
        for room in 12..22 {
            let board = Simulated::new();
            board.get().room = room;
            let mut control = board.open().unwrap();
            assert!(control.apply(&[RED; 2], &[1, 1, 0, 0]).is_err());
            assert_eq!(board.sent().len(), room);
            // What was only partly sent is sent again, not taken as shown.
            board.get().room = usize::MAX;
            control.apply(&[RED; 2], &[1, 1, 0, 0]).unwrap();
            let c = board.get();
            assert_eq!((c.logo, c.headers[0][0]), ([[255, 0, 0]; 2], [255, 0, 0]));
        }
    }

    #[test]
    fn odd_zone_lists_do_no_harm() {
        let board = Simulated::new();
        let mut control = board.open().unwrap();
        control.apply(&[], &[]).unwrap();
        control.apply(&[RED], &[1, 5, 5, 5]).unwrap();
        control.apply(&[RED; 200], &[1, 199]).unwrap();
        control.apply(&[RED; 6], &[1, 1, 1, 1, 1, 1]).unwrap();
        assert_eq!(board.get().headers.map(|h| h[0]), [[255, 0, 0]; 3]);
    }
}
