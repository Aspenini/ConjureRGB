//! Logitech HID++ 2.0, feature 0x8070 "Color LED Effects", as on the G502 HERO.
//!
//! See `docs/hardware/logitech-color-leds.md`. Only three functions with an effect are used:
//! software control on, software control off, and "set zone effect" with persistence 0, which
//! changes working memory and never the mouse's flash. DPI, buttons and onboard profiles are
//! other features and are not touched.

use crate::Reports;
use rgb_core::{Control, DeviceError, ExitAction, Rgb};
use std::time::{Duration, Instant};

const LONG: u8 = 0x11;
/// The device itself, when it is connected by cable.
const WIRED: u8 = 0xff;
/// Marks our requests, so answers to another program are not taken for ours.
const SOFTWARE: u8 = 0x0c;
const ROOT: u8 = 0x00;
const COLOR_LED_EFFECTS: u16 = 0x8070;

const GET_FEATURE: u8 = 0x00;
const GET_INFO: u8 = 0x00;
const GET_ZONE: u8 = 0x10;
const GET_EFFECT: u8 = 0x20;
const SET_EFFECT: u8 = 0x30;
const SET_SOFTWARE_CONTROL: u8 = 0x80;

const FIXED_COLOR: u16 = 0x0001;
/// The registry's zones for this protocol: primary, then logo.
pub const ZONES: usize = 2;

const ANSWER: Duration = Duration::from_millis(250);
/// Colour writes that may go wrong in a row, such as while the mouse is busy.
const TOLERATED: u32 = 8;

type Params = [u8; 16];

fn request(feature: u8, function: u8, params: &[u8]) -> [u8; 20] {
    let mut report = [0; 20];
    report[..4].copy_from_slice(&[LONG, WIRED, feature, function | SOFTWARE]);
    report[4..4 + params.len()].copy_from_slice(params);
    report
}

/// Parameters of "set zone effect" for a fixed colour. Byte 12 is persistence and stays 0.
fn fixed_color(zone: u8, effect: u8, c: Rgb) -> Params {
    let mut p = [0; 16];
    p[..5].copy_from_slice(&[zone, effect, c.r, c.g, c.b]);
    p
}

pub struct ColorLeds<R> {
    io: R,
    feature: u8,
    /// Index of the fixed-colour effect in each zone.
    fixed: [u8; ZONES],
    shown: [Option<Rgb>; ZONES],
    failures: u32,
}

impl<R: Reports> ColorLeds<R> {
    /// Checks that the device is what the registry says, then takes software control.
    pub fn open(io: R) -> Result<Self, DeviceError> {
        let mut device =
            ColorLeds { io, feature: ROOT, fixed: [0; ZONES], shown: [None; ZONES], failures: 0 };
        let [hi, lo] = COLOR_LED_EFFECTS.to_be_bytes();
        let feature = device.ask(GET_FEATURE, &[hi, lo])?[0];
        if feature == 0 {
            return Err(DeviceError::Unexpected("it has no color LED feature".into()));
        }
        device.feature = feature;
        let zones = device.ask(GET_INFO, &[])?[0];
        if usize::from(zones) != ZONES {
            return Err(DeviceError::Unexpected(format!("{zones} light zones instead of {ZONES}")));
        }
        for zone in 0..ZONES as u8 {
            device.fixed[usize::from(zone)] = device.find_fixed_color(zone)?;
        }
        device.ask(SET_SOFTWARE_CONTROL, &[1, 1])?;
        Ok(device)
    }

    fn find_fixed_color(&mut self, zone: u8) -> Result<u8, DeviceError> {
        let effects = self.ask(GET_ZONE, &[zone])?[3];
        for effect in 0..effects.min(16) {
            let info = self.ask(GET_EFFECT, &[zone, effect])?;
            if u16::from_be_bytes([info[2], info[3]]) == FIXED_COLOR {
                return Ok(effect);
            }
        }
        Err(DeviceError::Unexpected(format!("zone {zone} cannot show a fixed color")))
    }

    /// Sends a request and waits for its answer, passing over other traffic.
    fn ask(&mut self, function: u8, params: &[u8]) -> Result<Params, DeviceError> {
        let request = request(self.feature, function, params);
        self.io.write(&request)?;
        let deadline = Instant::now() + ANSWER;
        let mut report = [0; 64];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(length) = self.io.read(&mut report, left)? else {
                return Err(DeviceError::Io("the device did not answer".into()));
            };
            if length < 20 || report[1] != WIRED {
                continue;
            }
            if report[..4] == request[..4] {
                return Ok(std::array::from_fn(|i| report[4 + i]));
            }
            // HID++ 2.0 and 1.0 errors repeat the feature and function they are about.
            if matches!(report[2], 0xff | 0x8f) && report[3..5] == request[2..4] {
                return Err(DeviceError::Io(format!("the device refused (code {})", report[5])));
            }
        }
    }

    fn show(&mut self, zone: usize, color: Rgb) -> Result<(), DeviceError> {
        if self.shown[zone] == Some(color) {
            return Ok(());
        }
        match self.ask(SET_EFFECT, &fixed_color(zone as u8, self.fixed[zone], color)) {
            Ok(_) => {
                self.shown[zone] = Some(color);
                self.failures = 0;
                Ok(())
            }
            Err(DeviceError::Io(_)) if self.failures < TOLERATED => {
                self.failures += 1;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

impl<R: Reports> Control for ColorLeds<R> {
    fn apply(&mut self, colors: &[Rgb], _: &[usize]) -> Result<(), DeviceError> {
        colors.iter().take(ZONES).enumerate().try_for_each(|(zone, c)| self.show(zone, *c))
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        let color = match action {
            ExitAction::Release => return self.ask(SET_SOFTWARE_CONTROL, &[0, 0]).map(drop),
            ExitAction::TurnOff => Rgb::BLACK,
            ExitAction::StaticColor { color } => color,
            ExitAction::KeepLast | ExitAction::Rainbow | ExitAction::RestorePrevious => {
                return Ok(());
            }
        };
        // This is the last chance to be right, so failures count from here.
        self.failures = TOLERATED;
        self.shown = [None; ZONES];
        self.apply(&[color; ZONES], &[1; ZONES])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct Mouse(Arc<Mutex<Model>>);

    /// A model of the mouse's answers, with another program's traffic mixed in.
    struct Model {
        zones: u8,
        has_feature: bool,
        silent: bool,
        sent: Vec<Vec<u8>>,
        answers: VecDeque<[u8; 20]>,
    }

    impl Mouse {
        fn new() -> Self {
            Mouse(Arc::new(Mutex::new(Model {
                zones: 2,
                has_feature: true,
                silent: false,
                sent: Vec::new(),
                answers: VecDeque::new(),
            })))
        }

        fn sent(&self) -> Vec<Vec<u8>> {
            std::mem::take(&mut self.0.lock().unwrap().sent)
        }
    }

    impl Reports for Mouse {
        fn write(&mut self, r: &[u8]) -> Result<(), DeviceError> {
            let mut m = self.0.lock().unwrap();
            m.sent.push(r.to_vec());
            if m.silent {
                return Ok(());
            }
            let mut answer: [u8; 20] = r.try_into().unwrap();
            match (r[2], r[3] & 0xf0) {
                (ROOT, GET_FEATURE) => answer[4] = if m.has_feature { 2 } else { 0 },
                (2, GET_INFO) => answer[4] = m.zones,
                (2, GET_ZONE) => answer[7] = 3,
                // Effects of a zone: off, fixed colour, cycling.
                (2, GET_EFFECT) => answer[6..8].copy_from_slice(&[0, r[5]]),
                (2, SET_EFFECT | SET_SOFTWARE_CONTROL) => {}
                other => panic!("unexpected request {other:?}"),
            }
            let mut foreign = answer;
            foreign[3] = r[3] & 0xf0 | 0x01;
            foreign[4] = 0xee;
            m.answers.extend([foreign, answer]);
            Ok(())
        }

        fn read(&mut self, out: &mut [u8], _: Duration) -> Result<Option<usize>, DeviceError> {
            let next = self.0.lock().unwrap().answers.pop_front();
            Ok(next.map(|a| {
                out[..20].copy_from_slice(&a);
                20
            }))
        }
    }

    const RED: Rgb = Rgb::new(255, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    #[test]
    fn colors_are_sent_once_and_never_saved() {
        let mouse = Mouse::new();
        let mut leds = ColorLeds::open(mouse.clone()).unwrap();
        assert_eq!(mouse.sent().last().unwrap()[..6], [0x11, 0xff, 2, 0x8c, 1, 1]);

        leds.apply(&[RED, BLUE], &[1, 1]).unwrap();
        let sent = mouse.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0][..9], [0x11, 0xff, 2, 0x3c, 0, 1, 255, 0, 0]);
        assert_eq!(sent[1][..9], [0x11, 0xff, 2, 0x3c, 1, 1, 0, 0, 255]);
        assert!(sent.iter().all(|r| r.len() == 20 && r[9..].iter().all(|b| *b == 0)));

        leds.apply(&[RED, RED], &[1, 1]).unwrap();
        assert_eq!(mouse.sent().len(), 1, "only the zone that changed");
    }

    #[test]
    fn each_ending_sends_what_it_says() {
        let end = |action| {
            let mouse = Mouse::new();
            let mut leds = ColorLeds::open(mouse.clone()).unwrap();
            leds.apply(&[RED, RED], &[1, 1]).unwrap();
            mouse.sent();
            leds.finish(action).unwrap();
            mouse.sent()
        };
        assert!(end(ExitAction::KeepLast).is_empty());
        assert_eq!(end(ExitAction::Release)[0][..6], [0x11, 0xff, 2, 0x8c, 0, 0]);
        assert_eq!(end(ExitAction::TurnOff)[1][4..9], [1, 1, 0, 0, 0]);
        assert_eq!(end(ExitAction::StaticColor { color: BLUE })[0][4..9], [0, 1, 0, 0, 255]);
    }

    #[test]
    fn an_unexpected_device_is_left_alone() {
        for change in [|m: &mut Model| m.zones = 3, |m: &mut Model| m.has_feature = false] {
            let mouse = Mouse::new();
            change(&mut mouse.0.lock().unwrap());
            assert!(matches!(ColorLeds::open(mouse.clone()), Err(DeviceError::Unexpected(_))));
            let questions = [GET_INFO, GET_ZONE, GET_EFFECT];
            assert!(mouse.sent().iter().all(|r| questions.contains(&(r[3] & 0xf0))));
        }
    }

    #[test]
    fn silence_is_tolerated_only_for_a_while() {
        let mouse = Mouse::new();
        let mut leds = ColorLeds::open(mouse.clone()).unwrap();
        mouse.0.lock().unwrap().silent = true;
        let ok = (0..50u8).take_while(|i| leds.apply(&[Rgb::new(*i, 0, 1)], &[1]).is_ok()).count();
        assert_eq!(ok, TOLERATED as usize);
    }
}
