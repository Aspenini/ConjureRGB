use rexf::{Document, LoopMode, Sampler, Values};

/// A sampler that can also run its effect backwards.
pub struct Player {
    sampler: Sampler,
    /// Seconds after which the effect repeats exactly.
    period: f64,
    /// Total length, for effects that end.
    total: Option<f64>,
    pub reverse: bool,
}

impl Player {
    pub fn new(document: &Document, values: &Values, reverse: bool) -> Result<Self, String> {
        let sampler = Sampler::new(document, values).map_err(|e| e.to_string())?;
        let passes = match (document.looping.mode, document.looping.count) {
            (LoopMode::Once, _) => Some(1),
            (_, count) => count,
        };
        let back = if document.looping.mode == LoopMode::PingPong { 2.0 } else { 1.0 };
        Ok(Player {
            sampler,
            period: document.duration * back,
            total: passes.map(|n| f64::from(n) * document.duration),
            reverse,
        })
    }

    pub fn set_time(&mut self, t: f64) {
        self.sampler.set_time(match (self.reverse, self.total) {
            (false, _) => t,
            (true, Some(total)) => (total - t).max(0.0),
            (true, None) => (-t).rem_euclid(self.period),
        });
    }

    pub fn sampler(&self) -> &Sampler {
        &self.sampler
    }

    /// Whether later times look different from `t`.
    pub fn moves_after(&self, t: f64) -> bool {
        self.sampler.is_animated() && self.total.is_none_or(|total| t < total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_mirrors_time() {
        let source = include_str!("../../../assets/effects/rainbow.rexf");
        let document = Document::from_json(source).unwrap();
        let mut forward = Player::new(&document, &Values::new(), false).unwrap();
        let mut back = Player::new(&document, &Values::new(), true).unwrap();
        forward.set_time(document.duration * 0.75);
        back.set_time(document.duration * 5.25);
        assert_eq!(forward.sampler().rgb8(0.3, 0.5), back.sampler().rgb8(0.3, 0.5));
        assert!(forward.moves_after(1e9));
    }
}
