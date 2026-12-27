//! Finding out how many LEDs are on a header, by lighting one at a time and asking.

/// A search for the last LED. LEDs are counted from 1 here, as people do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finder {
    pub device: String,
    pub zone: String,
    /// The LED that is lit now.
    pub led: usize,
    /// The highest LED seen lit; 0 before the first.
    lit: usize,
    /// The lowest LED that stayed dark, if any did.
    dark: Option<usize>,
    most: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Light(usize),
    /// This many LEDs are attached.
    Found(usize),
}

impl Finder {
    pub fn new(device: &str, zone: &str, most: usize) -> Self {
        Finder { device: device.into(), zone: zone.into(), led: 1, lit: 0, dark: None, most }
    }

    /// Takes the answer to "is it on?" and picks the next LED. Doubles until one stays dark, so
    /// short strips are quick, then halves what is left.
    pub fn answer(&mut self, on: bool) -> Next {
        if on {
            self.lit = self.led;
        } else {
            self.dark = Some(self.led);
        }
        let end = self.dark.unwrap_or(self.most + 1);
        if end <= self.lit + 1 {
            return Next::Found(self.lit);
        }
        self.led = match self.dark {
            None => (self.lit * 2).min(self.most),
            Some(dark) => (self.lit + dark) / 2,
        };
        Next::Light(self.led)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_length_is_found_quickly() {
        let mut longest = 0;
        for most in [1, 2, 7, 120] {
            for attached in 0..=most {
                let mut finder = Finder::new("d", "z", most);
                let mut asked = 1;
                loop {
                    assert!((1..=most).contains(&finder.led));
                    match finder.answer(finder.led <= attached) {
                        Next::Light(led) => assert_eq!(led, finder.led),
                        Next::Found(n) => {
                            assert_eq!(n, attached, "of {most}");
                            break;
                        }
                    }
                    asked += 1;
                }
                longest = longest.max(asked);
                if [7, 12].contains(&attached) && most == 120 {
                    println!("{attached} LEDs took {asked} questions");
                }
            }
        }
        println!("never more than {longest}");
        assert!(longest <= 14);
    }
}
