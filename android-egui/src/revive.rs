//! When to ask Termux to start the phone bridge again after Android killed it.
//!
//! Only a bridge that has answered before is revived (so an unset-up Termux isn't poked over and
//! over), after a short wait (a requested restart comes back by itself), then at a slower pace during a long outage.

use std::time::{Duration, Instant};

const FIRST_AFTER: Duration = Duration::from_secs(5);
const RETRY_AFTER: Duration = Duration::from_secs(30);
const SLOW_RETRY: Duration = Duration::from_secs(120);

#[derive(Debug, Default)]
pub(crate) struct Revive {
    seen: bool,
    /// When the current outage began, or the last start command was due.
    since: Option<Instant>,
    tries: u8,
}

impl Revive {
    pub(crate) fn connected(&mut self) {
        *self = Self { seen: true, ..Self::default() };
    }

    /// Call on every failed attempt. True: send the start command now.
    pub(crate) fn due(&mut self, now: Instant) -> bool {
        if !self.seen {
            return false;
        }
        let since = *self.since.get_or_insert(now);
        let wait = match self.tries {
            0 => FIRST_AFTER,
            1 | 2 => RETRY_AFTER,
            _ => SLOW_RETRY,
        };
        if now.duration_since(since) < wait {
            return false;
        }
        self.since = Some(now);
        self.tries = self.tries.saturating_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_pokes_a_bridge_that_has_not_answered() {
        let (mut r, t) = (Revive::default(), Instant::now());
        assert!(!r.due(t));
        assert!(!r.due(t + RETRY_AFTER));
    }

    #[test]
    fn backs_off_until_it_reconnects() {
        let (mut r, t) = (Revive::default(), Instant::now());
        r.connected();
        assert!(!r.due(t));
        assert!(r.due(t + FIRST_AFTER));
        assert!(!r.due(t + FIRST_AFTER * 2));
        assert!(r.due(t + FIRST_AFTER + RETRY_AFTER));
        assert!(r.due(t + FIRST_AFTER + RETRY_AFTER * 2));
        assert!(!r.due(t + RETRY_AFTER * 4));
        assert!(r.due(t + FIRST_AFTER + RETRY_AFTER * 2 + SLOW_RETRY));
        r.connected();
        assert!(!r.due(t));
        assert!(r.due(t + FIRST_AFTER));
    }
}
