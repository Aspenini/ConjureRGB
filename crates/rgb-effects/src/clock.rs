use std::time::Instant;

/// The one clock every device shares, so they always show the same moment of an effect.
///
/// It runs on monotonic time and can change speed or stop without the effect jumping.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    anchor: Instant,
    /// Effect time at the anchor, in seconds.
    base: f64,
    /// Effect seconds per real second.
    rate: f64,
}

impl Clock {
    pub fn new(now: Instant, base: f64, rate: f64) -> Self {
        Clock { anchor: now, base, rate }
    }

    /// Seconds into the effect. Never negative.
    pub fn time(&self, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(self.anchor).as_secs_f64();
        (self.base + elapsed * self.rate).max(0.0)
    }

    pub fn set_rate(&mut self, now: Instant, rate: f64) {
        *self = Clock::new(now, self.time(now), rate);
    }

    pub fn restart(&mut self, now: Instant) {
        *self = Clock::new(now, 0.0, self.rate);
    }

    pub fn is_running(&self) -> bool {
        self.rate != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn changing_speed_or_stopping_does_not_jump() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut clock = Clock::new(start, 0.0, 1.0);
        clock.set_rate(at(10), 2.0);
        assert_eq!(clock.time(at(10)), 10.0);
        assert_eq!(clock.time(at(15)), 20.0);
        clock.set_rate(at(15), 0.0);
        assert_eq!(clock.time(at(500)), 20.0);
        clock.set_rate(at(500), 1.0);
        assert_eq!(clock.time(at(501)), 21.0);
    }
}
