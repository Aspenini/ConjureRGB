use crate::live::{Binding, bindings, senses_of};
use rexf::{Document, LoopMode, Sampler, Value, Values};
use rgb_core::{Live, Sense};

/// A sampler that can also run its effect backwards.
pub struct Player {
    sampler: Sampler,
    /// Seconds after which the effect repeats exactly.
    period: f64,
    /// Total length, for effects that end.
    total: Option<f64>,
    pub reverse: bool,
    /// For effects that follow more than time.
    follower: Option<Box<Follower>>,
}

struct Follower {
    document: Document,
    /// What was chosen, with the latest readings among it.
    values: Values,
    bindings: Vec<Binding>,
    senses: Vec<Sense>,
}

impl Player {
    pub fn new(document: &Document, values: &Values, reverse: bool) -> Result<Self, String> {
        let sampler = Sampler::new(document, values).map_err(|e| e.to_string())?;
        let passes = match (document.looping.mode, document.looping.count) {
            (LoopMode::Once, _) => Some(1),
            (_, count) => count,
        };
        let back = if document.looping.mode == LoopMode::PingPong { 2.0 } else { 1.0 };
        let bindings = bindings(document, values);
        let follower = (!bindings.is_empty()).then(|| {
            let mut values = values.clone();
            for b in &bindings {
                match &b.chosen {
                    Some(chosen) => values.insert(b.parameter.clone(), chosen.clone()),
                    None => values.remove(&b.parameter),
                };
            }
            let (document, senses) = (document.clone(), senses_of(&bindings));
            Box::new(Follower { document, values, bindings, senses })
        });
        // A reading that was somehow stored as a choice does not count.
        let sampler = match &follower {
            Some(f) => Sampler::new(document, &f.values).map_err(|e| e.to_string())?,
            None => sampler,
        };
        Ok(Player {
            follower,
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

    /// What the effect follows besides time.
    pub fn senses(&self) -> &[Sense] {
        self.follower.as_ref().map_or(&[], |f| &f.senses)
    }

    /// Takes in new readings; without any the effect shows its defaults. Call
    /// [`Player::set_time`] afterwards.
    pub fn set_live(&mut self, live: Option<&Live>) {
        self.follow(|b| live.and_then(|l| b.value(l)));
    }

    /// Sets everything the effect follows to the same share of its range, for a picture of it.
    pub fn set_share(&mut self, share: f64) {
        self.follow(|b| b.at(share));
    }

    fn follow(&mut self, value: impl Fn(&Binding) -> Option<Value>) {
        let Some(follower) = &mut self.follower else { return };
        let mut changed = false;
        for binding in &follower.bindings {
            let new = value(binding).or_else(|| binding.chosen.clone());
            if follower.values.get(&binding.parameter) != new.as_ref() {
                changed = true;
                match new {
                    Some(new) => follower.values.insert(binding.parameter.clone(), new),
                    None => follower.values.remove(&binding.parameter),
                };
            }
        }
        if changed && let Ok(sampler) = Sampler::new(&follower.document, &follower.values) {
            self.sampler = sampler;
        }
    }

    pub fn sampler(&self) -> &Sampler {
        &self.sampler
    }

    /// Whether later times look different from `t`, or may.
    pub fn moves_after(&self, t: f64) -> bool {
        self.follower.is_some()
            || self.sampler.is_animated() && self.total.is_none_or(|total| t < total)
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
