use std::{
    ffi::OsStr,
    time::{Duration, Instant},
};

const DEFAULT_TEARDOWN_SECS: u64 = 30;
const MAX_TEARDOWN_SECS: u64 = 86_400;
pub const CLI_WAKE_GRACE: Duration = Duration::from_secs(10);

/// Environment switches are process-local, so parse them once rather than in
/// every event-loop callback. Settings can still change live.
pub struct MemoryPolicy {
    force_sleep: Option<bool>,
    delay: Duration,
}

impl MemoryPolicy {
    pub fn from_environment() -> Self {
        Self::from_values(
            std::env::var_os("CHATDESK_WEB_DEEP_SLEEP").as_deref(),
            std::env::var("CHATDESK_WEB_TEARDOWN_SECS").ok().as_deref(),
        )
    }

    fn from_values(force_sleep: Option<&OsStr>, delay_secs: Option<&str>) -> Self {
        let delay = delay_secs
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_TEARDOWN_SECS)
            .min(MAX_TEARDOWN_SECS);
        Self {
            force_sleep: force_sleep.map(|value| value != "0"),
            delay: Duration::from_secs(delay),
        }
    }

    pub fn defer_startup(&self, hidden_with_tray: bool, sleep_selected: bool) -> bool {
        hidden_with_tray && self.force_sleep.unwrap_or(sleep_selected)
    }

    pub fn deadline(
        &self,
        hidden_since: Option<Instant>,
        sleep_selected: bool,
        manual_sleep: bool,
        cli_awake_until: Option<Instant>,
    ) -> Option<Instant> {
        if !manual_sleep && !self.force_sleep.unwrap_or(sleep_selected) {
            return None;
        }
        let due = hidden_since? + self.delay;
        Some(cli_awake_until.map_or(due, |grace| grace.max(due)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_startup_requires_a_tray_and_effective_sleep_mode() {
        let normal = MemoryPolicy::from_values(None, None);
        assert!(!normal.defer_startup(true, false));
        assert!(!normal.defer_startup(false, true));
        assert!(normal.defer_startup(true, true));

        let balanced = MemoryPolicy::from_values(Some(OsStr::new("0")), None);
        assert!(!balanced.defer_startup(true, true));
        let sleeping = MemoryPolicy::from_values(Some(OsStr::new("1")), None);
        assert!(sleeping.defer_startup(true, false));
        assert!(!sleeping.defer_startup(false, false));
    }

    #[test]
    fn balanced_stays_alive_unless_manual_sleep_was_requested() {
        let now = Instant::now();
        let policy = MemoryPolicy::from_values(Some(OsStr::new("0")), None);
        assert_eq!(policy.deadline(Some(now), true, false, None), None);
        assert_eq!(
            policy.deadline(Some(now), false, true, None),
            Some(now + Duration::from_secs(30))
        );
        assert_eq!(policy.deadline(None, false, true, None), None);
    }

    #[test]
    fn cli_work_gets_a_grace_period_without_shortening_longer_idle_delay() {
        let now = Instant::now();
        let grace = Some(now + CLI_WAKE_GRACE);
        let instant = MemoryPolicy::from_values(None, Some("0"));
        assert_eq!(instant.deadline(Some(now), true, false, None), Some(now));
        assert_eq!(instant.deadline(Some(now), true, false, grace), grace);

        let normal = MemoryPolicy::from_values(None, Some("invalid"));
        assert_eq!(
            normal.deadline(Some(now), true, false, grace),
            Some(now + Duration::from_secs(30))
        );
        let capped = MemoryPolicy::from_values(None, Some(" 999999 "));
        assert_eq!(
            capped.deadline(Some(now), true, false, grace),
            Some(now + Duration::from_secs(MAX_TEARDOWN_SECS))
        );
    }
}
