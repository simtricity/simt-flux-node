//! Keeps the node from holding the hardware awake on old setpoints.
//!
//! A read is enough to satisfy most watchdogs. If reads get through but setpoints do not, the device
//! would go on for ever within limits that may no longer be safe. So the node then sends it nothing, and
//! lets the watchdog run out (FN-097).

/// This many refusals in a row, while the hardware still answers reads.
const REFUSALS: u32 = 3;
/// Then try one setpoint this often. Each try may wake the device, so it must be seldom.
const TRY_EVERY_S: f64 = 60.0;

#[derive(Default)]
pub struct Link {
    refused: u32,
    quiet_until: f64,
}

impl Link {
    /// Not until a setpoint has been taken again.
    pub fn may_read(&self) -> bool {
        self.refused < REFUSALS
    }

    pub fn may_write(&self, now: f64) -> bool {
        self.may_read() || now >= self.quiet_until
    }

    /// Notes how a write went. True if the node now goes quiet.
    pub fn wrote(&mut self, now: f64, answered: bool, taken: bool) -> bool {
        let was_reading = self.may_read();
        if taken {
            self.refused = 0;
        } else if answered {
            self.refused += 1;
        }
        // With no answer to a read either, the watchdog is not being satisfied: just keep trying.
        if !self.may_read() {
            self.quiet_until = now + TRY_EVERY_S;
        }
        was_reading && !self.may_read()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_setpoints_end_in_silence() {
        let mut l = Link::default();
        assert!(!l.wrote(0.0, true, false) && !l.wrote(1.0, true, false));
        assert!(l.may_read() && l.may_write(1.0), "a refusal or two is let pass");
        assert!(l.wrote(2.0, true, false));
        assert!((3..62).all(|t| !l.may_read() && !l.may_write(f64::from(t))), "it must be silent");
        // One try, with no read. Refused again: silent again.
        assert!(!l.may_read() && l.may_write(62.0));
        l.wrote(62.0, false, false);
        assert!(!l.may_read() && !l.may_write(121.0) && l.may_write(122.0));
        l.wrote(122.0, false, true);
        assert!(l.may_read() && l.may_write(123.0));
    }

    #[test]
    fn a_refusal_now_and_then_or_a_cut_link_does_not() {
        let mut l = Link::default();
        for t in 0..100 {
            l.wrote(f64::from(t), true, t % 3 == 0);
            assert!(l.may_read());
        }
        l.wrote(100.0, true, true);
        for t in 101..200 {
            l.wrote(f64::from(t), false, false);
            assert!(
                l.may_read() && l.may_write(f64::from(t)),
                "it must notice when the link is back"
            );
        }
    }
}
