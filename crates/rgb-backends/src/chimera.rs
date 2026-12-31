//! iBUYPOWER's Chimera KM10 keyboard and mouse.
//!
//! See `docs/hardware/ibuypower-chimera.md`. Both take feature reports with id 0x08. Every report
//! this driver can send is a [`Report`]; none of them is known to save anything.

use rgb_core::{Control, DeviceError, ExitAction, Rgb};

/// Bytes in a report, with its id.
pub const LENGTH: usize = 33;
/// Colors in one of the keyboard's reports.
const BLOCK: usize = 9;

const ID: u8 = 0x08;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Keyboard,
    Mouse,
}

impl Model {
    pub const fn leds(self) -> usize {
        match self {
            Model::Keyboard => 24,
            Model::Mouse => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// Whether the device plays its own effect or shows the colors it is sent.
    OwnEffect(Model, bool),
    /// `block` counts from 0 in steps of nine LEDs.
    KeyboardColors {
        block: u8,
        colors: [Rgb; BLOCK],
    },
    MouseColors([Rgb; Model::Mouse.leds()]),
}

impl Report {
    pub fn bytes(self) -> [u8; LENGTH] {
        let mut b = [0; LENGTH];
        b[0] = ID;
        match self {
            Report::OwnEffect(Model::Keyboard, on) => {
                b[1..4].copy_from_slice(&[0x09, 0xf9, on.into()]);
            }
            Report::OwnEffect(Model::Mouse, on) => b[1..3].copy_from_slice(&[0x2d, on.into()]),
            Report::KeyboardColors { block, colors } => {
                b[1..4].copy_from_slice(&[0x08, 0xf8, block + 1]);
                fill(&mut b[6..], &colors);
            }
            Report::MouseColors(colors) => {
                b[1..3].copy_from_slice(&[0x1d, 0x01]);
                fill(&mut b[3..], &colors);
            }
        }
        b
    }
}

fn fill(bytes: &mut [u8], colors: &[Rgb]) {
    for (led, c) in bytes.as_chunks_mut::<3>().0.iter_mut().zip(colors) {
        *led = [c.r, c.g, c.b];
    }
}

/// The one collection that takes these reports.
pub trait Port: Send {
    fn send(&mut self, report: Report) -> Result<(), DeviceError>;
}

pub struct Chimera<P> {
    port: P,
    model: Model,
}

impl<P: Port> Chimera<P> {
    /// Stops the device's own effect.
    pub fn open(mut port: P, model: Model) -> Result<Self, DeviceError> {
        port.send(Report::OwnEffect(model, false))?;
        Ok(Chimera { port, model })
    }

    /// LEDs without a color go dark.
    fn show(&mut self, colors: &[Rgb]) -> Result<(), DeviceError> {
        let colors = &colors[..colors.len().min(self.model.leds())];
        let color = |i: usize| colors.get(i).copied().unwrap_or(Rgb::BLACK);
        match self.model {
            Model::Keyboard => (0..Model::Keyboard.leds().div_ceil(BLOCK)).try_for_each(|block| {
                let colors = std::array::from_fn(|i| color(block * BLOCK + i));
                self.port.send(Report::KeyboardColors { block: block as u8, colors })
            }),
            Model::Mouse => self.port.send(Report::MouseColors(std::array::from_fn(color))),
        }
    }
}

impl<P: Port> Control for Chimera<P> {
    fn apply(&mut self, colors: &[Rgb], _: &[usize]) -> Result<(), DeviceError> {
        self.show(colors)
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        match action {
            ExitAction::Release => self.port.send(Report::OwnEffect(self.model, true)),
            ExitAction::TurnOff => self.show(&[]),
            ExitAction::StaticColor { color } => self.show(&vec![color; self.model.leds()]),
            ExitAction::KeepLast | ExitAction::Rainbow | ExitAction::RestorePrevious => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Wire(Arc<Mutex<Vec<[u8; 33]>>>);

    impl Port for Wire {
        fn send(&mut self, report: Report) -> Result<(), DeviceError> {
            self.0.lock().unwrap().push(report.bytes());
            Ok(())
        }
    }

    impl Wire {
        fn sent(&self) -> Vec<[u8; 33]> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    fn ramp(count: u8) -> Vec<Rgb> {
        (1..=count).map(|i| Rgb::new(i, 100 + i, 200 + i)).collect()
    }

    #[test]
    fn a_keyboard_picture_is_three_reports() {
        let wire = Wire::default();
        let mut keyboard = Chimera::open(wire.clone(), Model::Keyboard).unwrap();
        let taken = wire.sent();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0][..5], [8, 9, 0xf9, 0, 0]);

        keyboard.apply(&ramp(24), &[24]).unwrap();
        let sent = wire.sent();
        assert_eq!(sent.len(), 3);
        for (i, report) in sent.iter().enumerate() {
            assert_eq!(report[..6], [8, 8, 0xf8, i as u8 + 1, 0, 0]);
        }
        assert_eq!(sent[0][6..9], [1, 101, 201]);
        assert_eq!(sent[0][30..], [9, 109, 209]);
        assert_eq!(sent[1][6..9], [10, 110, 210]);
        assert_eq!(sent[2][21..24], [24, 124, 224]);
        assert_eq!(sent[2][24..], [0; 9], "there are 24 LEDs, not 27");
    }

    #[test]
    fn a_mouse_picture_is_one_report() {
        let wire = Wire::default();
        let mut mouse = Chimera::open(wire.clone(), Model::Mouse).unwrap();
        assert_eq!(wire.sent()[0][..4], [8, 0x2d, 0, 0]);
        mouse.apply(&ramp(3), &[3]).unwrap();
        let sent = wire.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0][..12], [8, 0x1d, 1, 1, 101, 201, 2, 102, 202, 3, 103, 203]);
        assert_eq!(sent[0][12..], [0; 21]);
    }

    #[test]
    fn each_ending_does_what_it_says() {
        for (model, release) in
            [(Model::Keyboard, [8, 9, 0xf9, 1]), (Model::Mouse, [8, 0x2d, 1, 0])]
        {
            let end = |action| {
                let wire = Wire::default();
                let mut device = Chimera::open(wire.clone(), model).unwrap();
                wire.sent();
                device.finish(action).unwrap();
                wire.sent()
            };
            let released = end(ExitAction::Release);
            assert_eq!(released.len(), 1);
            assert_eq!(released[0][..4], release);
            assert!(end(ExitAction::KeepLast).is_empty());

            let lit = |reports: Vec<[u8; 33]>| {
                let from = if model == Model::Keyboard { 6 } else { 3 };
                reports.iter().flat_map(|r| r[from..].to_vec()).filter(|b| *b == 77).count()
            };
            assert_eq!(lit(end(ExitAction::TurnOff)), 0);
            let color = Rgb::new(77, 77, 77);
            assert_eq!(lit(end(ExitAction::StaticColor { color })), model.leds() * 3);
        }
    }

    #[test]
    fn too_many_or_too_few_colors_do_no_harm() {
        for model in [Model::Keyboard, Model::Mouse] {
            let wire = Wire::default();
            let mut device = Chimera::open(wire.clone(), model).unwrap();
            wire.sent();
            device.apply(&ramp(40), &[40]).unwrap();
            let many = wire.sent();
            device.apply(&ramp(model.leds() as u8), &[]).unwrap();
            assert_eq!(wire.sent(), many);
            device.apply(&[], &[]).unwrap();
            assert_eq!(wire.sent().len(), many.len());
        }
    }
}
