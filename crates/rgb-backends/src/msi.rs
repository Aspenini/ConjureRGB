//! The lighting controller on MSI's GeForce RTX 50 Gaming Trio cards.
//!
//! See `docs/hardware/msi-blackwell.md`. The controller is at address 0x68 on the graphics
//! card's I²C port 1, a bus separate from the PC's memory and sensors. Every register this
//! driver can write is in [`Register`]; the one that saves settings to the card is not.

use rgb_core::{Control, DeviceError, ExitAction, Rgb};
use std::time::Duration;

pub const ADDRESS: u8 = 0x68;
pub const PORT: u8 = 1;
pub const LEDS: usize = 6;

/// The controller needs a moment after each of the setup writes.
const SETTLE: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Register {
    Colors = 0x04,
    /// 0 for per-LED colours, 1 for one colour.
    SingleColor = 0x06,
    Effect = 0x20,
    Control = 0x46,
}

/// Writes to the lighting controller. Implementations send to [`ADDRESS`] and nowhere else.
pub trait I2c: Send {
    fn write(&mut self, register: Register, data: &[u8]) -> Result<(), DeviceError>;
}

fn frame(colors: &[Rgb]) -> [u8; 1 + LEDS * 5] {
    let mut data = [0; 1 + LEDS * 5];
    data[0] = 1;
    for (i, led) in data[1..].as_chunks_mut::<5>().0.iter_mut().enumerate() {
        let c = colors.get(i).copied().unwrap_or(Rgb::BLACK);
        *led = [i as u8, c.r, c.g, c.b, 1];
    }
    data
}

pub struct GamingTrio<B> {
    bus: B,
}

impl<B: I2c> GamingTrio<B> {
    /// Switches the controller to per-LED colours.
    pub fn open(bus: B) -> Result<Self, DeviceError> {
        let mut card = GamingTrio { bus };
        for (register, value) in
            [(Register::Control, 1), (Register::SingleColor, 0), (Register::Effect, 0)]
        {
            card.bus.write(register, &[value])?;
            std::thread::sleep(SETTLE);
        }
        Ok(card)
    }
}

impl<B: I2c> Control for GamingTrio<B> {
    fn apply(&mut self, colors: &[Rgb], _: &[usize]) -> Result<(), DeviceError> {
        self.bus.write(Register::Colors, &frame(colors))
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        match action {
            ExitAction::TurnOff => self.apply(&[], &[]),
            ExitAction::StaticColor { color } => self.apply(&[color; LEDS], &[LEDS]),
            // How to hand the lights back to the card's own effect is not known.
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
    use std::sync::{Arc, Mutex};

    type Writes = Vec<(u8, Vec<u8>)>;

    #[derive(Clone, Default)]
    struct Bus(Arc<Mutex<Writes>>);

    impl I2c for Bus {
        fn write(&mut self, register: Register, data: &[u8]) -> Result<(), DeviceError> {
            self.0.lock().unwrap().push((register as u8, data.to_vec()));
            Ok(())
        }
    }

    impl Bus {
        fn sent(&self) -> Writes {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    #[test]
    fn a_frame_is_one_block_of_six_leds() {
        let bus = Bus::default();
        let mut card = GamingTrio::open(bus.clone()).unwrap();
        assert_eq!(bus.sent(), [(0x46, vec![1]), (0x06, vec![0]), (0x20, vec![0])]);

        let colors: Vec<Rgb> = (0..6).map(|i| Rgb::new(i, 10 + i, 20 + i)).collect();
        card.apply(&colors, &[3, 3]).unwrap();
        let sent = bus.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, 0x04);
        assert_eq!(sent[0].1.len(), 31);
        assert_eq!(sent[0].1[..11], [1, 0, 0, 10, 20, 1, 1, 1, 11, 21, 1]);
        assert_eq!(sent[0].1[26..], [5, 5, 15, 25, 1]);
    }

    #[test]
    fn nothing_is_ever_saved_to_the_card() {
        let bus = Bus::default();
        let mut card = GamingTrio::open(bus.clone()).unwrap();
        for action in [
            ExitAction::TurnOff,
            ExitAction::KeepLast,
            ExitAction::StaticColor { color: Rgb::WHITE },
            ExitAction::Release,
        ] {
            card.finish(action).unwrap();
        }
        assert!(bus.sent().iter().all(|(r, _)| [0x04, 0x06, 0x20, 0x46].contains(r)));
    }

    #[test]
    fn turning_off_is_a_black_frame() {
        let bus = Bus::default();
        GamingTrio::open(bus.clone()).unwrap().finish(ExitAction::TurnOff).unwrap();
        let last = bus.sent().pop().unwrap();
        let led = |i: usize| last.1[1 + i * 5..][..5].to_vec();
        assert!((0..LEDS).all(|i| led(i) == [i as u8, 0, 0, 0, 1]));
    }
}
