//! Decides when a low battery alert fires.
//! Pure state machine: no I/O and no clock.

use crate::model::{Device, Severity};
use std::collections::HashMap;

/// A threshold re-arms when the level is this far above it.
const REARM_MARGIN: u8 = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Nothing,
    /// The level is low. Read again 10 s later, then call with `confirmed`.
    Confirm,
    Fire(Severity),
}

struct Armed {
    low: bool,
    critical: bool,
}

pub struct Alerts {
    low: u8,
    critical: u8,
    states: HashMap<String, Armed>,
}

impl Alerts {
    pub fn new(low_percent: u8, critical_percent: u8) -> Self {
        Self { low: low_percent, critical: critical_percent, states: HashMap::new() }
    }

    /// `confirmed` is true for the second read of a low value.
    pub fn check(&mut self, device: &Device, confirmed: bool) -> Verdict {
        let Some(level) = device.level else { return Verdict::Nothing };
        if device.stale {
            return Verdict::Nothing;
        }
        let state =
            self.states.entry(device.id.clone()).or_insert(Armed { low: true, critical: true });
        let charging = device.charging == Some(true);
        if charging || level >= self.low.saturating_add(REARM_MARGIN) {
            state.low = true;
        }
        if charging || level >= self.critical.saturating_add(REARM_MARGIN) {
            state.critical = true;
        }
        if charging {
            return Verdict::Nothing;
        }
        let severity = if level < self.critical && state.critical {
            Severity::Critical
        } else if level < self.low && state.low && level >= self.critical {
            Severity::Low
        } else {
            return Verdict::Nothing;
        };
        if !confirmed {
            return Verdict::Confirm;
        }
        // Critical also covers the low alert.
        state.critical = state.critical && severity != Severity::Critical;
        state.low = false;
        Verdict::Fire(severity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Link};

    fn device(level: Option<u8>, charging: Option<bool>, stale: bool) -> Device {
        Device {
            id: "d".into(),
            name: "d".into(),
            kind: Kind::Mouse,
            link: Link::Dongle,
            level,
            charging,
            stale,
        }
    }

    fn at(level: u8) -> Device {
        device(Some(level), None, false)
    }

    /// Runs the two step flow that the worker does.
    fn fire(alerts: &mut Alerts, device: &Device) -> Option<Severity> {
        match alerts.check(device, false) {
            Verdict::Confirm => match alerts.check(device, true) {
                Verdict::Fire(s) => Some(s),
                _ => None,
            },
            Verdict::Fire(s) => Some(s),
            Verdict::Nothing => None,
        }
    }

    fn alerts() -> Alerts {
        Alerts::new(20, 5)
    }

    #[test]
    fn low_needs_confirmation() {
        let mut a = alerts();
        assert_eq!(a.check(&at(19), false), Verdict::Confirm);
        assert_eq!(a.check(&at(19), true), Verdict::Fire(Severity::Low));
    }

    #[test]
    fn failed_confirmation_does_not_fire() {
        let mut a = alerts();
        assert_eq!(a.check(&at(19), false), Verdict::Confirm);
        assert_eq!(a.check(&at(25), true), Verdict::Nothing);
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
    }

    #[test]
    fn fires_once_per_threshold() {
        let mut a = alerts();
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
        assert_eq!(fire(&mut a, &at(18)), None);
        assert_eq!(fire(&mut a, &at(10)), None);
        assert_eq!(fire(&mut a, &at(4)), Some(Severity::Critical));
        assert_eq!(fire(&mut a, &at(3)), None);
    }

    #[test]
    fn no_alert_at_threshold_or_above() {
        let mut a = alerts();
        assert_eq!(a.check(&at(20), false), Verdict::Nothing);
        assert_eq!(a.check(&at(80), false), Verdict::Nothing);
    }

    #[test]
    fn first_seen_critical_fires_only_critical() {
        let mut a = alerts();
        assert_eq!(fire(&mut a, &at(4)), Some(Severity::Critical));
        assert_eq!(fire(&mut a, &at(4)), None);
        assert_eq!(fire(&mut a, &at(19)), None);
    }

    #[test]
    fn noise_around_20_fires_once() {
        let mut a = alerts();
        let mut count = 0;
        for level in [21, 19, 22, 18, 24, 19, 21, 17, 29, 19] {
            count += fire(&mut a, &at(level)).is_some() as u32;
        }
        assert_eq!(count, 1);
    }

    #[test]
    fn low_rearms_ten_points_above() {
        let mut a = alerts();
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
        assert_eq!(fire(&mut a, &at(29)), None);
        assert_eq!(fire(&mut a, &at(19)), None);
        assert_eq!(fire(&mut a, &at(30)), None);
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
    }

    #[test]
    fn critical_rearms_ten_points_above() {
        let mut a = alerts();
        assert_eq!(fire(&mut a, &at(4)), Some(Severity::Critical));
        assert_eq!(fire(&mut a, &at(14)), None);
        assert_eq!(fire(&mut a, &at(4)), None);
        assert_eq!(fire(&mut a, &at(15)), None);
        assert_eq!(fire(&mut a, &at(4)), Some(Severity::Critical));
    }

    #[test]
    fn charging_never_fires_and_rearms() {
        let mut a = alerts();
        assert_eq!(fire(&mut a, &device(Some(10), Some(true), false)), None);
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
        assert_eq!(fire(&mut a, &device(Some(19), Some(true), false)), None);
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
    }

    #[test]
    fn stale_never_fires() {
        let mut a = alerts();
        assert_eq!(a.check(&device(Some(3), None, true), false), Verdict::Nothing);
        assert_eq!(fire(&mut a, &at(3)), Some(Severity::Critical));
    }

    #[test]
    fn unknown_level_never_fires() {
        let mut a = alerts();
        assert_eq!(a.check(&device(None, None, false), false), Verdict::Nothing);
    }

    #[test]
    fn return_after_disconnect_keeps_state() {
        let mut a = alerts();
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
        // The device is gone for some polls, then returns.
        assert_eq!(fire(&mut a, &at(19)), None);
    }

    #[test]
    fn devices_are_independent() {
        let mut a = alerts();
        let mut other = at(19);
        other.id = "e".into();
        assert_eq!(fire(&mut a, &at(19)), Some(Severity::Low));
        assert_eq!(fire(&mut a, &other), Some(Severity::Low));
    }
}
