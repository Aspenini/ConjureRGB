//! HID LampArray, the open USB standard behind Windows Dynamic Lighting (HID Usage Tables,
//! page 0x59).
//!
//! See `docs/hardware/lamp-array.md`. Colours are sent as range updates, with neighbours of the
//! same colour in one range.

use rgb_core::{Control, DeviceError, ExitAction, Opened, Rgb, Zone};

pub const USAGE_PAGE: u16 = 0x59;
pub const USAGE: u16 = 0x01;
/// More lamps than any real device has. A larger claim is not believed.
const MOST: u32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attributes {
    pub lamps: u32,
    /// Size of the device in micrometres.
    pub width: u32,
    pub height: u32,
}

/// The reports of the standard, already decoded.
pub trait Lamps: Send {
    fn attributes(&mut self) -> Result<Attributes, DeviceError>;
    /// Where a lamp is, in micrometres from the upper left corner.
    fn position(&mut self, lamp: u32) -> Result<[u32; 2], DeviceError>;
    /// Whether the device plays its own effect.
    fn set_autonomous(&mut self, on: bool) -> Result<(), DeviceError>;
    /// Colours lamps `first..=last`. `complete` makes the device show all updates so far.
    fn set_range(
        &mut self,
        first: u32,
        last: u32,
        color: Rgb,
        complete: bool,
    ) -> Result<(), DeviceError>;
}

pub struct LampArray<L> {
    io: L,
    count: usize,
}

impl<L: Lamps + 'static> LampArray<L> {
    pub fn open(mut io: L) -> Result<Opened, DeviceError> {
        let a = io.attributes()?;
        if a.lamps == 0 || a.lamps > MOST {
            return Err(DeviceError::Unexpected(format!("it reports {} lamps", a.lamps)));
        }
        let part = |v: u32, of: u32| if of == 0 { 0.5 } else { (v as f32 / of as f32).min(1.0) };
        let mut places = Vec::with_capacity(a.lamps as usize);
        for lamp in 0..a.lamps {
            let [x, y] = io.position(lamp)?;
            places.push([part(x, a.width), part(y, a.height)]);
        }
        io.set_autonomous(false)?;
        Ok(Opened {
            control: Box::new(LampArray { io, count: places.len() }),
            zones: Some(vec![Zone::new("lamps", "Lamps", places)]),
        })
    }
}

impl<L: Lamps> Control for LampArray<L> {
    fn apply(&mut self, colors: &[Rgb], _: &[usize]) -> Result<(), DeviceError> {
        let colors = &colors[..colors.len().min(self.count)];
        let mut first = 0;
        for run in colors.chunk_by(|a, b| a == b) {
            let end = first + run.len();
            self.io.set_range(first as u32, end as u32 - 1, run[0], end == colors.len())?;
            first = end;
        }
        Ok(())
    }

    fn finish(&mut self, action: ExitAction) -> Result<(), DeviceError> {
        let color = match action {
            ExitAction::Release => return self.io.set_autonomous(true),
            ExitAction::TurnOff => Rgb::BLACK,
            ExitAction::StaticColor { color } => color,
            ExitAction::KeepLast | ExitAction::Rainbow | ExitAction::RestorePrevious => {
                return Ok(());
            }
        };
        self.io.set_range(0, self.count as u32 - 1, color, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, PartialEq)]
    enum Sent {
        Autonomous(bool),
        Range(u32, u32, Rgb, bool),
    }

    #[derive(Clone)]
    struct Fake(u32, Arc<Mutex<Vec<Sent>>>);

    impl Lamps for Fake {
        fn attributes(&mut self) -> Result<Attributes, DeviceError> {
            Ok(Attributes { lamps: self.0, width: 300, height: 0 })
        }
        fn position(&mut self, lamp: u32) -> Result<[u32; 2], DeviceError> {
            Ok([lamp * 100, 0])
        }
        fn set_autonomous(&mut self, on: bool) -> Result<(), DeviceError> {
            self.1.lock().unwrap().push(Sent::Autonomous(on));
            Ok(())
        }
        fn set_range(&mut self, a: u32, b: u32, c: Rgb, done: bool) -> Result<(), DeviceError> {
            self.1.lock().unwrap().push(Sent::Range(a, b, c, done));
            Ok(())
        }
    }

    #[test]
    fn neighbours_of_one_color_share_an_update() {
        let fake = Fake(4, Arc::default());
        let mut opened = LampArray::open(fake.clone()).unwrap();
        let zones = opened.zones.unwrap();
        assert_eq!(
            zones[0].leds,
            [[0.0, 0.5], [100.0 / 300.0, 0.5], [200.0 / 300.0, 0.5], [1.0, 0.5]]
        );
        let (red, blue) = (Rgb::new(255, 0, 0), Rgb::new(0, 0, 255));
        opened.control.apply(&[red, red, red, blue], &[4]).unwrap();
        opened.control.finish(ExitAction::Release).unwrap();
        assert_eq!(
            *fake.1.lock().unwrap(),
            [
                Sent::Autonomous(false),
                Sent::Range(0, 2, red, false),
                Sent::Range(3, 3, blue, true),
                Sent::Autonomous(true),
            ]
        );
    }

    #[test]
    fn an_absurd_lamp_count_is_refused() {
        for lamps in [0, MOST + 1] {
            let fake = Fake(lamps, Arc::default());
            assert!(LampArray::open(fake.clone()).is_err());
            assert!(fake.1.lock().unwrap().is_empty());
        }
    }
}
