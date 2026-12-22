//! What a standby in light sleep does while it lasts, apart from the
//! hardware: when it turns into a real power-off, when the battery figure on
//! the sleep screen is drawn again and when to look for an update.
//!
//! On external power every standby is a light sleep, whatever mode is set
//! (see [`stays_in_light_sleep`]): the battery figure can follow the charge
//! and updates can be looked for, at no cost to the battery. Once the cable
//! is gone, [`StandbyPolicy::power_off_due`] brings the chosen mode back.
//!
//! Time is passed in, in seconds from any fixed moment, so all of this is
//! tested on the host.

use std::time::Duration;

use crate::app::display::StandbyMode;

/// How long [`StandbyMode::Mixed`] stays in light sleep on battery before it
/// powers off.
pub const MIXED_POWER_OFF_SECONDS: u64 = 24 * 60 * 60;
/// How long after the cable is pulled the modes that do not use light sleep
/// on battery go back to their own standby: long enough for a cable that is
/// only being moved.
pub const UNPLUGGED_POWER_OFF_SECONDS: u64 = 60;
/// How often updates are looked for on external power.
pub const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// How long the chip stays awake after a look at the battery on external
/// power, for a computer on the other end of the cable to find the serial
/// port, which light sleep switches off.
pub const USB_HOST_WAIT: Duration = Duration::from_secs(2);
/// While charging the figure is drawn again every this many points; on
/// battery, where it moves a point in hours, at every point.
const CHARGING_BADGE_STEP: u8 = 5;
/// On battery a figure that goes up is the gauge wavering, until it is up by
/// this much.
const BATTERY_BADGE_RISE: u8 = 3;

/// The battery as the sleep screen shows it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BatteryBadge {
    /// `None` when the gauge could not be read or there is no battery.
    pub percent: Option<u8>,
    /// On external power, charging or already full.
    pub external: bool,
}

impl BatteryBadge {
    /// Whether `now` differs enough from this one, on the glass, to be worth
    /// a refresh.
    #[must_use]
    pub fn needs_redraw(self, now: Self) -> bool {
        if self.external != now.external {
            return true;
        }
        match (self.percent, now.percent) {
            (_, None) => false,
            (None, Some(_)) => true,
            (Some(shown), Some(percent)) if now.external => {
                shown.abs_diff(percent) >= CHARGING_BADGE_STEP || (percent == 100 && shown != 100)
            }
            (Some(shown), Some(percent)) => {
                percent < shown || percent >= shown.saturating_add(BATTERY_BADGE_RISE)
            }
        }
    }
}

/// Whether a standby is a light sleep, given the mode set and the power the
/// device is on.
#[must_use]
pub const fn stays_in_light_sleep(mode: StandbyMode, external: bool) -> bool {
    external || matches!(mode, StandbyMode::LightSleep | StandbyMode::Mixed)
}

/// Whether to look for an update now. Only on external power, and
/// [`UPDATE_CHECK_INTERVAL`] after the last time (`None`: never, this boot).
#[must_use]
pub fn update_check_due(external: bool, since_last: Option<Duration>) -> bool {
    external && since_last.map_or(true, |elapsed| elapsed >= UPDATE_CHECK_INTERVAL)
}

/// Whether the chip has to stay awake for the USB serial port: a computer is
/// using it, or may be about to find it. On a charger, which never answers,
/// that is only [`USB_HOST_WAIT`] after each look at the battery.
#[must_use]
pub fn stays_awake_for_usb(external: bool, host: bool, since_look: Option<Duration>) -> bool {
    external && (host || since_look.map_or(true, |elapsed| elapsed < USB_HOST_WAIT))
}

/// One light-sleep standby, from entry to wake or power-off.
#[derive(Clone, Copy, Debug)]
pub struct StandbyPolicy {
    mode: StandbyMode,
    /// Since when it has been on battery without a break; `None` on external
    /// power.
    on_battery_since: Option<u64>,
    /// Powering off was tried and did not work: stay in light sleep.
    power_off_failed: bool,
}

impl StandbyPolicy {
    #[must_use]
    pub const fn new(mode: StandbyMode, external: bool, now: u64) -> Self {
        Self {
            mode,
            on_battery_since: if external { None } else { Some(now) },
            power_off_failed: false,
        }
    }

    #[must_use]
    pub const fn mode(self) -> StandbyMode {
        self.mode
    }

    /// Whether the light sleep is to end in the mode's own standby now. Call
    /// at every look at the battery: external power starts the wait over.
    pub fn power_off_due(&mut self, external: bool, now: u64) -> bool {
        if external {
            self.on_battery_since = None;
            return false;
        }
        let since = *self.on_battery_since.get_or_insert(now);
        let wait = match self.mode {
            StandbyMode::LightSleep => return false,
            StandbyMode::Mixed => MIXED_POWER_OFF_SECONDS,
            StandbyMode::PowerOff | StandbyMode::DeepSleep => UNPLUGGED_POWER_OFF_SECONDS,
        };
        !self.power_off_failed && now.saturating_sub(since) >= wait
    }

    pub fn note_power_off_failed(&mut self) {
        self.power_off_failed = true;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        stays_awake_for_usb, stays_in_light_sleep, update_check_due, BatteryBadge, StandbyPolicy,
        MIXED_POWER_OFF_SECONDS, UNPLUGGED_POWER_OFF_SECONDS, USB_HOST_WAIT,
    };
    use crate::app::display::StandbyMode;

    const MODES: [StandbyMode; 4] = [
        StandbyMode::PowerOff,
        StandbyMode::Mixed,
        StandbyMode::LightSleep,
        StandbyMode::DeepSleep,
    ];

    fn badge(percent: u8, external: bool) -> BatteryBadge {
        BatteryBadge {
            percent: Some(percent),
            external,
        }
    }

    #[test]
    fn on_the_cable_every_mode_is_a_light_sleep_and_never_powers_off() {
        for mode in MODES {
            assert!(stays_in_light_sleep(mode, true));
            let mut policy = StandbyPolicy::new(mode, true, 0);
            assert!(!policy.power_off_due(true, 10 * MIXED_POWER_OFF_SECONDS));
        }
        assert!(stays_in_light_sleep(StandbyMode::Mixed, false));
        assert!(stays_in_light_sleep(StandbyMode::LightSleep, false));
        assert!(!stays_in_light_sleep(StandbyMode::PowerOff, false));
        assert!(!stays_in_light_sleep(StandbyMode::DeepSleep, false));
    }

    #[test]
    fn a_computer_keeps_the_serial_port_awake_and_a_charger_does_not() {
        assert!(stays_awake_for_usb(true, true, Some(10 * USB_HOST_WAIT)));
        assert!(stays_awake_for_usb(true, false, None));
        assert!(stays_awake_for_usb(true, false, Some(USB_HOST_WAIT / 2)));
        assert!(!stays_awake_for_usb(true, false, Some(USB_HOST_WAIT)));
        assert!(!stays_awake_for_usb(false, true, None));
        assert!(!stays_awake_for_usb(false, false, None));
    }

    #[test]
    fn mixed_powers_off_after_a_day_on_battery() {
        let mut policy = StandbyPolicy::new(StandbyMode::Mixed, false, 100);
        assert!(!policy.power_off_due(false, 100 + MIXED_POWER_OFF_SECONDS - 1));
        assert!(policy.power_off_due(false, 100 + MIXED_POWER_OFF_SECONDS));
    }

    #[test]
    fn the_cable_starts_the_day_over() {
        let mut policy = StandbyPolicy::new(StandbyMode::Mixed, false, 0);
        let plugged = MIXED_POWER_OFF_SECONDS - 10;
        assert!(!policy.power_off_due(true, plugged));
        assert!(!policy.power_off_due(false, plugged + 60));
        assert!(!policy.power_off_due(false, plugged + MIXED_POWER_OFF_SECONDS));
        assert!(policy.power_off_due(false, plugged + 60 + MIXED_POWER_OFF_SECONDS));
    }

    #[test]
    fn unplugging_goes_back_to_the_mode_set() {
        for mode in [StandbyMode::PowerOff, StandbyMode::DeepSleep] {
            let mut policy = StandbyPolicy::new(mode, true, 0);
            assert!(!policy.power_off_due(false, 1_000));
            assert!(!policy.power_off_due(false, 1_000 + UNPLUGGED_POWER_OFF_SECONDS - 1));
            assert!(policy.power_off_due(false, 1_000 + UNPLUGGED_POWER_OFF_SECONDS));
        }
        let mut policy = StandbyPolicy::new(StandbyMode::LightSleep, false, 0);
        assert!(!policy.power_off_due(false, 100 * MIXED_POWER_OFF_SECONDS));
    }

    #[test]
    fn a_power_off_that_failed_is_not_tried_again() {
        let mut policy = StandbyPolicy::new(StandbyMode::Mixed, false, 0);
        assert!(policy.power_off_due(false, MIXED_POWER_OFF_SECONDS));
        policy.note_power_off_failed();
        assert!(!policy.power_off_due(false, 2 * MIXED_POWER_OFF_SECONDS));
    }

    #[test]
    fn the_badge_is_redrawn_only_when_it_says_something_new() {
        // On battery: every point down, but not a gauge wavering upwards.
        assert!(!badge(93, false).needs_redraw(badge(93, false)));
        assert!(badge(93, false).needs_redraw(badge(92, false)));
        assert!(!badge(93, false).needs_redraw(badge(95, false)));
        assert!(badge(93, false).needs_redraw(badge(96, false)));
        // Charging: every five points, and full.
        assert!(!badge(60, true).needs_redraw(badge(64, true)));
        assert!(badge(60, true).needs_redraw(badge(65, true)));
        assert!(badge(98, true).needs_redraw(badge(100, true)));
        assert!(!badge(100, true).needs_redraw(badge(100, true)));
        // The cable going in or out shows at once.
        assert!(badge(60, false).needs_redraw(badge(60, true)));
        assert!(badge(60, true).needs_redraw(badge(60, false)));
        // A failed reading leaves the last figure alone.
        let unread = BatteryBadge::default();
        assert!(!badge(60, false).needs_redraw(unread));
        assert!(unread.needs_redraw(badge(60, false)));
    }

    #[test]
    fn updates_are_looked_for_hourly_and_only_on_the_cable() {
        assert!(update_check_due(true, None));
        assert!(!update_check_due(false, None));
        assert!(!update_check_due(true, Some(Duration::from_secs(3_599))));
        assert!(update_check_due(true, Some(Duration::from_secs(3_600))));
        assert!(!update_check_due(false, Some(Duration::from_secs(9_999))));
    }
}
