use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDateTime, TimeZone, Timelike};
use serde::{Deserialize, Serialize};

use crate::errors::CoreError;

const MINUTES_PER_DAY: usize = 1440;
const MINUTES_PER_WEEK: usize = 7 * MINUTES_PER_DAY;

/// Recurring weekly Quiet Hours window.
/// - `day_of_week`: `0 = Monday .. 6 = Sunday`.
/// - `start_minute`: `0..1440` (inclusive start).
/// - `end_minute`: `0..=1440` (exclusive end; wraps past midnight into `(day_of_week + 1) % 7`
///   when `end_minute < start_minute`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietWindow {
    pub day_of_week: u8,
    pub start_minute: u16,
    pub end_minute: u16,
}

impl QuietWindow {
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.day_of_week > 6 {
            return Err(CoreError::InvalidSchedule(format!(
                "day_of_week {} out of range 0..=6",
                self.day_of_week
            )));
        }
        if self.start_minute >= 1440 {
            return Err(CoreError::InvalidSchedule(format!(
                "start_minute {} out of range 0..1440",
                self.start_minute
            )));
        }
        if self.end_minute > 1440 {
            return Err(CoreError::InvalidSchedule(format!(
                "end_minute {} out of range 0..=1440",
                self.end_minute
            )));
        }
        if self.start_minute == self.end_minute {
            return Err(CoreError::InvalidSchedule(
                "start_minute and end_minute must not be equal".to_string(),
            ));
        }
        Ok(())
    }
}

/// Temporary or indefinite manual pause overriding all Collectives and Compute Targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualPause {
    pub until_unix: Option<i64>,
    pub reason: String,
}

/// Fail-closed weekly Quiet Hours schedule + optional manual pause.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietHoursSchedule {
    pub windows: Vec<QuietWindow>,
    pub manual_pause: Option<ManualPause>,
}

impl QuietHoursSchedule {
    /// Fail-closed fallback schedule where every minute of every day is quiet.
    pub fn all_quiet_fail_closed() -> Self {
        let windows = (0u8..7)
            .map(|day_of_week| QuietWindow {
                day_of_week,
                start_minute: 0,
                end_minute: 1440,
            })
            .collect();
        Self {
            windows,
            manual_pause: Some(ManualPause {
                until_unix: None,
                reason: "fail-closed schedule fallback".to_string(),
            }),
        }
    }

    /// Validate all windows in the schedule.
    pub fn validate(&self) -> Result<(), CoreError> {
        for window in &self.windows {
            window.validate()?;
        }
        Ok(())
    }

    /// Parse JSON into a validated `QuietHoursSchedule` with fail-closed semantics:
    /// on ANY parse or validation failure, preserves `previous_valid` (if provided and valid)
    /// or falls back to `all_quiet_fail_closed()`. NEVER fails open.
    pub fn parse_fail_closed(
        json: &str,
        previous_valid: Option<&QuietHoursSchedule>,
    ) -> QuietHoursSchedule {
        if let Ok(parsed) = serde_json::from_str::<QuietHoursSchedule>(json)
            && parsed.validate().is_ok()
        {
            return parsed;
        }
        if let Some(prev) = previous_valid
            && prev.validate().is_ok()
        {
            return prev.clone();
        }
        Self::all_quiet_fail_closed()
    }

    /// Whether a manual pause is active at `now_unix`.
    pub fn is_manually_paused_at(&self, now_unix: i64) -> bool {
        match &self.manual_pause {
            None => false,
            Some(pause) => match pause.until_unix {
                None => true,
                Some(until) => now_unix < until,
            },
        }
    }

    fn build_weekly_bitmap(&self) -> [bool; MINUTES_PER_WEEK] {
        let mut quiet = [false; MINUTES_PER_WEEK];
        for w in &self.windows {
            if w.validate().is_err() {
                // Fail-closed if an unvalidated schedule is somehow evaluated directly.
                return [true; MINUTES_PER_WEEK];
            }
            let day_offset = (w.day_of_week as usize) * MINUTES_PER_DAY;
            if w.start_minute < w.end_minute {
                for m in (w.start_minute as usize)..(w.end_minute as usize) {
                    quiet[day_offset + m] = true;
                }
            } else {
                // Wraps past midnight into the next day.
                for m in (w.start_minute as usize)..MINUTES_PER_DAY {
                    quiet[day_offset + m] = true;
                }
                let next_day_offset = (((w.day_of_week as usize) + 1) % 7) * MINUTES_PER_DAY;
                for m in 0..(w.end_minute as usize) {
                    quiet[next_day_offset + m] = true;
                }
            }
        }
        quiet
    }

    fn minute_of_week(local_dt: NaiveDateTime) -> usize {
        let day = local_dt.weekday().num_days_from_monday() as usize;
        let hour = local_dt.hour() as usize;
        let min = local_dt.minute() as usize;
        day * MINUTES_PER_DAY + hour * 60 + min
    }

    /// Weekly windows use wall minutes, so both occurrences of a repeated
    /// minute have the same quiet status. Manual pauses are checked at admission.
    pub fn is_quiet_at_tz<Tz: TimeZone>(&self, now: DateTime<Tz>) -> bool {
        self.build_weekly_bitmap()[Self::minute_of_week(now.naive_local())]
    }

    pub fn is_quiet_at(&self, local_dt: NaiveDateTime) -> bool {
        self.is_quiet_at_tz(local_dt.and_utc())
    }

    fn seconds_until_tz<Tz: TimeZone>(&self, now: DateTime<Tz>, quiet: bool) -> Option<u64> {
        let bitmap = self.build_weekly_bitmap();
        let local = now.naive_local();
        if bitmap[Self::minute_of_week(local)] == quiet {
            return Some(0);
        }
        if !bitmap.contains(&quiet) {
            return None;
        }

        // A spring gap can skip the week's only matching window. Include
        // another recurrence plus a day for offset changes.
        let tz = now.timezone();
        let utc = now.naive_utc();
        let first = 60 - i64::from(local.second());
        for minute in 0..(2 * MINUTES_PER_WEEK + MINUTES_PER_DAY) {
            let seconds = first + minute as i64 * 60;
            let Some(next) = utc.checked_add_signed(Duration::seconds(seconds)) else {
                return quiet.then_some(seconds as u64);
            };
            let wall = tz.from_utc_datetime(&next).naive_local();
            if bitmap[Self::minute_of_week(wall)] == quiet {
                return Some(seconds as u64);
            }
        }
        None
    }

    /// Real seconds to the next quiet minute, or zero if already quiet.
    pub fn seconds_until_quiet_tz<Tz: TimeZone>(&self, now: DateTime<Tz>) -> Option<u64> {
        self.seconds_until_tz(now, true)
    }

    pub fn seconds_until_quiet(&self, local_dt: NaiveDateTime) -> Option<u64> {
        self.seconds_until_quiet_tz(local_dt.and_utc())
    }

    /// Real seconds to the next open minute, or zero if already open.
    pub fn seconds_until_open_tz<Tz: TimeZone>(&self, now: DateTime<Tz>) -> Option<u64> {
        self.seconds_until_tz(now, false)
    }

    pub fn seconds_until_open(&self, local_dt: NaiveDateTime) -> Option<u64> {
        self.seconds_until_open_tz(local_dt.and_utc())
    }

    /// During a fold, both possible starts must allow the entire job,
    /// including any manual pause that covers only the earlier instant.
    pub fn can_admit_at_tz<Tz: TimeZone>(
        &self,
        now: DateTime<Tz>,
        estimated_duration_s: u64,
    ) -> Result<(), &'static str> {
        let check = |instant: DateTime<Tz>| {
            let timestamp = instant.timestamp();
            self.check_admission(
                self.seconds_until_quiet_tz(instant),
                timestamp,
                estimated_duration_s,
            )
        };
        match now.timezone().from_local_datetime(&now.naive_local()) {
            LocalResult::Single(instant) => check(instant),
            LocalResult::Ambiguous(first, second) => {
                check(first)?;
                check(second)
            }
            LocalResult::None => Err("quiet_hours"),
        }
    }

    /// Treats local time as UTC for manual pauses.
    pub fn can_admit(
        &self,
        local_dt: NaiveDateTime,
        estimated_duration_s: u64,
    ) -> Result<(), &'static str> {
        self.can_admit_at_tz(local_dt.and_utc(), estimated_duration_s)
    }

    /// Check naive Quiet Hours and the supplied absolute manual pause clock.
    pub fn can_admit_at(
        &self,
        local_dt: NaiveDateTime,
        now_unix: i64,
        estimated_duration_s: u64,
    ) -> Result<(), &'static str> {
        self.check_admission(
            self.seconds_until_quiet(local_dt),
            now_unix,
            estimated_duration_s,
        )
    }

    fn check_admission(
        &self,
        quiet_in: Option<u64>,
        now_unix: i64,
        estimated_duration_s: u64,
    ) -> Result<(), &'static str> {
        if let Some(quiet_in_s) = quiet_in
            && (quiet_in_s == 0 || estimated_duration_s > quiet_in_s)
        {
            return Err("quiet_hours");
        }
        if self.is_manually_paused_at(now_unix) {
            return Err("paused");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, NaiveDate};

    // UTC in winter, UTC+1 in summer. Both transitions occur at 02:00 UTC.
    #[derive(Clone)]
    struct Seasonal;

    impl TimeZone for Seasonal {
        type Offset = FixedOffset;
        fn from_offset(_: &FixedOffset) -> Self {
            Self
        }

        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            let summer = dt(2026, 3, 8, 2, 0, 0)..dt(2026, 11, 1, 2, 0, 0);
            FixedOffset::east_opt(if summer.contains(utc) { 3600 } else { 0 }).unwrap()
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
            let winter = FixedOffset::east_opt(0).unwrap();
            let summer = FixedOffset::east_opt(3600).unwrap();
            match (
                self.offset_from_utc_datetime(&(*local - summer)) == summer,
                self.offset_from_utc_datetime(local) == winter,
            ) {
                (true, true) => LocalResult::Ambiguous(summer, winter),
                (true, false) => LocalResult::Single(summer),
                (false, true) => LocalResult::Single(winter),
                _ => LocalResult::None,
            }
        }

        fn offset_from_utc_date(&self, date: &NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        }

        fn offset_from_local_date(&self, date: &NaiveDate) -> LocalResult<FixedOffset> {
            self.offset_from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        }
    }

    fn sunday(start_minute: u16, end_minute: u16) -> QuietHoursSchedule {
        QuietHoursSchedule {
            windows: vec![QuietWindow {
                day_of_week: 6,
                start_minute,
                end_minute,
            }],
            manual_pause: None,
        }
    }

    #[test]
    fn spring_gap_skips_nonexistent_minutes() {
        let now = Seasonal.from_utc_datetime(&dt(2026, 3, 8, 1, 59, 30));
        let sched = sunday(180, 240);
        assert_eq!(sched.seconds_until_quiet_tz(now), Some(30));
        assert_eq!(sched.can_admit_at_tz(now, 30), Ok(()));
        assert_eq!(sched.can_admit_at_tz(now, 31), Err("quiet_hours"));
        assert_eq!(sunday(60, 180).seconds_until_open_tz(now), Some(30));
        assert_eq!(
            sunday(120, 150).seconds_until_quiet_tz(now),
            Some(7 * 86400 - 3600 + 30)
        );
    }

    #[test]
    fn fall_fold_counts_real_seconds_and_checks_both_starts() {
        let first = Seasonal.from_utc_datetime(&dt(2026, 11, 1, 1, 30, 0));
        let second = Seasonal.from_utc_datetime(&dt(2026, 11, 1, 2, 30, 0));
        assert_eq!(first.naive_local(), second.naive_local());
        let sched = sunday(120, 180);
        assert!(sched.is_quiet_at_tz(first) && sched.is_quiet_at_tz(second));
        assert_eq!(sched.seconds_until_open_tz(first), Some(5400));
        assert_eq!(sched.seconds_until_open_tz(second), Some(1800));
        let mut later = sunday(180, 240);
        assert_eq!(later.can_admit_at_tz(first, 1801), Err("quiet_hours"));
        later.manual_pause = Some(ManualPause {
            until_unix: Some(second.timestamp()),
            reason: "break".into(),
        });
        assert_eq!(later.can_admit_at_tz(second, 1), Err("paused"));
    }

    use super::*;

    fn dt(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(year, month, day)
            .unwrap()
            .and_hms_opt(hour, min, sec)
            .unwrap()
    }

    #[test]
    fn admission_checks_manual_pause_against_the_supplied_clock() {
        let local = dt(2026, 1, 5, 12, 0, 0);
        let until = local.and_utc().timestamp() + 1;
        for expiry in [None, Some(until)] {
            let sched = QuietHoursSchedule {
                windows: vec![],
                manual_pause: Some(ManualPause {
                    until_unix: expiry,
                    reason: "break".into(),
                }),
            };
            assert_eq!(sched.can_admit(local, 1), Err("paused"));
            assert_eq!(sched.can_admit_at(local, until - 1, 1), Err("paused"));
            assert_eq!(
                sched.can_admit_at(local, until, 1).is_ok(),
                expiry.is_some()
            );
            assert_eq!(
                sched.can_admit(dt(2026, 1, 5, 12, 0, 1), 1).is_ok(),
                expiry.is_some()
            );
        }
    }

    #[test]
    fn midnight_wrap_quiet_window_and_countdowns() {
        // 2026-01-05 is a Monday (day_of_week = 0)
        // Quiet Monday 22:00 -> Tuesday 07:00
        let sched = QuietHoursSchedule {
            windows: vec![QuietWindow {
                day_of_week: 0,
                start_minute: 22 * 60,
                end_minute: 7 * 60,
            }],
            manual_pause: None,
        };
        assert!(sched.validate().is_ok());

        // Monday 21:55:00 -> not quiet, 300s until quiet
        let mon_before = dt(2026, 1, 5, 21, 55, 0);
        assert!(!sched.is_quiet_at(mon_before));
        assert_eq!(sched.seconds_until_quiet(mon_before), Some(300));
        assert_eq!(sched.seconds_until_open(mon_before), Some(0));

        // Admission check: 180s fits, 301s rejected
        assert!(sched.can_admit(mon_before, 180).is_ok());
        assert_eq!(sched.can_admit(mon_before, 301), Err("quiet_hours"));

        // Monday 23:30:00 -> quiet
        let mon_late = dt(2026, 1, 5, 23, 30, 0);
        assert!(sched.is_quiet_at(mon_late));
        assert_eq!(sched.can_admit_at(mon_late, 0, 0), Err("quiet_hours"));
        assert_eq!(sched.seconds_until_quiet(mon_late), Some(0));
        assert_eq!(sched.seconds_until_open(mon_late), Some(7 * 3600 + 30 * 60));

        // Tuesday 02:15:30 -> still quiet from Monday's midnight wrap
        let tue_early = dt(2026, 1, 6, 2, 15, 30);
        assert!(sched.is_quiet_at(tue_early));
        assert_eq!(
            sched.seconds_until_open(tue_early),
            Some(4 * 3600 + 44 * 60 + 30)
        );
        assert_eq!(sched.can_admit(tue_early, 1), Err("quiet_hours"));

        // Tuesday 07:00:00 -> open again
        let tue_open = dt(2026, 1, 6, 7, 0, 0);
        assert!(!sched.is_quiet_at(tue_open));
    }

    #[test]
    fn parse_fail_closed_preserves_previous_or_locks_all_quiet() {
        let valid_prev = QuietHoursSchedule {
            windows: vec![QuietWindow {
                day_of_week: 2,
                start_minute: 60,
                end_minute: 120,
            }],
            manual_pause: None,
        };

        // Malformed JSON with previous valid -> preserves previous valid
        let preserved = QuietHoursSchedule::parse_fail_closed("{not valid json", Some(&valid_prev));
        assert_eq!(preserved, valid_prev);

        // Invalid window (day_of_week = 7) with no previous valid -> all quiet fail-closed!
        let bad_window_json = r#"{"windows":[{"day_of_week":7,"start_minute":0,"end_minute":60}],"manual_pause":null}"#;
        let locked = QuietHoursSchedule::parse_fail_closed(bad_window_json, None);
        let any_time = dt(2026, 1, 7, 14, 0, 0);
        assert!(locked.is_quiet_at(any_time));
        assert_eq!(locked.seconds_until_open(any_time), None);
        assert_eq!(locked.can_admit(any_time, 1), Err("quiet_hours"));

        // start == end is invalid and triggers fail-closed
        let equal_bounds_json = r#"{"windows":[{"day_of_week":0,"start_minute":600,"end_minute":600}],"manual_pause":null}"#;
        let locked2 = QuietHoursSchedule::parse_fail_closed(equal_bounds_json, None);
        assert!(locked2.is_quiet_at(any_time));
    }
}
