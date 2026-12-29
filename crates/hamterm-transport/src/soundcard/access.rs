//! Kanalzugriff: p-Persistenz-CSMA als reine Entscheidung ohne Zeitbezug.
//! Der Port-Thread liefert DCD und eine Zufallszahl und wartet selbst.

use std::time::Duration;

use crate::kiss::TncParams;

/// Slottime 0 gilt als 10 ms (kleinster KISS-Schritt).
const MIN_SLOTTIME: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessDecision {
    Transmit,
    WaitFor(Duration),
}

#[derive(Clone, Copy, Debug)]
pub struct ChannelAccess {
    params: TncParams,
}

impl ChannelAccess {
    pub fn new(params: TncParams) -> Self {
        Self { params }
    }

    /// Neue Werte ab der nächsten Entscheidung.
    pub fn set(&mut self, params: TncParams) {
        self.params = params;
    }

    /// Wird aufgerufen, wenn Frames warten. `random` ist gleichverteilt 0–255.
    pub fn decide(&mut self, dcd: bool, random: u8) -> AccessDecision {
        if self.params.full_duplex {
            return AccessDecision::Transmit;
        }
        if !dcd && random <= self.params.persist {
            return AccessDecision::Transmit;
        }
        let slot = Duration::from_millis(u64::from(self.params.slottime_ms));
        AccessDecision::WaitFor(slot.max(MIN_SLOTTIME))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(persist: u8, slottime_ms: u16, full_duplex: bool) -> ChannelAccess {
        ChannelAccess::new(TncParams {
            persist,
            slottime_ms,
            full_duplex,
            ..TncParams::default()
        })
    }

    #[test]
    fn full_duplex_ignores_dcd() {
        let mut a = access(0, 100, true);
        assert_eq!(a.decide(true, 255), AccessDecision::Transmit);
    }

    #[test]
    fn busy_channel_waits_slottime() {
        let mut a = access(255, 120, false);
        assert_eq!(
            a.decide(true, 0),
            AccessDecision::WaitFor(Duration::from_millis(120))
        );
    }

    #[test]
    fn persist_255_always_transmits() {
        let mut a = access(255, 100, false);
        for r in 0..=255u8 {
            assert_eq!(a.decide(false, r), AccessDecision::Transmit);
        }
    }

    #[test]
    fn persist_63_transmits_for_random_0_to_63_only() {
        let mut a = access(63, 100, false);
        for r in 0..=255u8 {
            let d = a.decide(false, r);
            if r <= 63 {
                assert_eq!(d, AccessDecision::Transmit, "random {r}");
            } else {
                assert_eq!(
                    d,
                    AccessDecision::WaitFor(Duration::from_millis(100)),
                    "random {r}"
                );
            }
        }
    }

    #[test]
    fn zero_slottime_waits_10ms() {
        let mut a = access(0, 0, false);
        assert_eq!(
            a.decide(true, 0),
            AccessDecision::WaitFor(Duration::from_millis(10))
        );
        assert_eq!(
            a.decide(false, 200),
            AccessDecision::WaitFor(Duration::from_millis(10))
        );
    }
}
