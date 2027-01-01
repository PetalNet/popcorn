//! UTC instants are localized separately so offset changes never shift a week.
use crate::{CollectiveStore, DAY, Result, STATES};
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Timelike, Utc};
use popcorn_core::{AvailabilityState, ComputeTargetId, NodeId, QuietHoursSchedule};
use rusqlite::params;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation {
    pub at_unix: i64,
    pub state: AvailabilityState,
    pub samples: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ForecastSlot {
    pub probability: Option<f64>,
    pub observed_weeks: usize,
    pub coverage_fraction: f64,
}

#[derive(Default, Clone)]
struct Counts {
    weeks: HashSet<chrono::IsoWeek>,
    available: f64,
    total: f64,
    samples: u64,
}
impl Counts {
    fn slot(&self, quiet: bool, width: u64) -> ForecastSlot {
        ForecastSlot {
            observed_weeks: self.weeks.len(),
            coverage_fraction: (self.samples as f64 / (8 * 12 * width) as f64).min(1.),
            probability: if quiet {
                Some(0.)
            } else if self.weeks.len() < 3 {
                None
            } else {
                Some(self.available / self.total)
            },
        }
    }
}

pub struct AvailabilityForecast<T: TimeZone> {
    now: DateTime<T>,
    schedule: QuietHoursSchedule,
    counts: [Counts; 168],
}
impl<T: TimeZone> AvailabilityForecast<T> {
    pub fn new(now: DateTime<T>, schedule: QuietHoursSchedule, history: &[Observation]) -> Self {
        let mut counts: [Counts; 168] = std::array::from_fn(|_| Counts::default());
        for o in history {
            let age = now.timestamp().saturating_sub(o.at_unix);
            if !(0..8 * 7 * DAY).contains(&age)
                || o.state == AvailabilityState::Unknown
                || o.samples == 0
            {
                continue;
            }
            let Some(at) = DateTime::<Utc>::from_timestamp(o.at_unix, 0) else {
                continue;
            };
            let at = at.with_timezone(&now.timezone());
            let c = &mut counts[index(&at)];
            let weight = 2f64.powf(-(age as f64) / (28 * DAY) as f64) * o.samples as f64;
            c.weeks.insert(at.iso_week());
            c.total += weight;
            c.samples += u64::from(o.samples);
            if matches!(
                o.state,
                AvailabilityState::Offered | AvailabilityState::Busy
            ) {
                c.available += weight
            }
        }
        Self {
            now,
            schedule,
            counts,
        }
    }
    pub fn forecast_for_horizon(&self, horizon_s: u64) -> ForecastSlot {
        let Some(at) = self
            .now
            .timestamp()
            .checked_add_unsigned(horizon_s)
            .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
        else {
            return ForecastSlot::default();
        };
        let at = at.with_timezone(&self.now.timezone());
        self.counts[index(&at)].slot(self.schedule.is_quiet_at_tz(at), 1)
    }
    pub fn build_7x24_heatmap(&self) -> [[ForecastSlot; 24]; 7] {
        let monday = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        std::array::from_fn(|d| {
            std::array::from_fn(|h| {
                let at = (monday + chrono::Duration::days(d as i64))
                    .and_hms_opt(h as u32, 0, 0)
                    .unwrap();
                self.counts[24 * d + h].slot(self.schedule.is_quiet_at(at), 1)
            })
        })
    }
    /// Two-hour cells suppress the mean when either hour is unknown.
    pub fn build_7x12_mobile_heatmap(&self) -> [[ForecastSlot; 12]; 7] {
        self.build_7x24_heatmap().map(|day| {
            std::array::from_fn(|i| {
                let (a, b) = (day[2 * i], day[2 * i + 1]);
                ForecastSlot {
                    probability: a.probability.zip(b.probability).map(|(a, b)| (a + b) / 2.),
                    observed_weeks: a.observed_weeks.min(b.observed_weeks),
                    coverage_fraction: (a.coverage_fraction + b.coverage_fraction) / 2.,
                }
            })
        })
    }
}
fn index<T: TimeZone>(dt: &DateTime<T>) -> usize {
    (dt.weekday().num_days_from_monday() * 24 + dt.hour()) as usize
}
impl CollectiveStore {
    pub fn observations(
        &self,
        writer: NodeId,
        target: &ComputeTargetId,
        since: i64,
    ) -> Result<Vec<Observation>> {
        let mut q = self.db.prepare(
            "SELECT at,state,1 FROM verified_leaves JOIN batches ON batch=id
                WHERE writer=?1 AND target=?2 AND at>=?3 AND NOT transition
                UNION ALL SELECT bucket,state,n FROM hourly_availability_summaries
                WHERE writer=?1 AND target=?2 AND bucket>=?3 ORDER BY 1",
        )?;
        Ok(
            q.query_map(params![writer.as_ref(), target.as_str(), since], |r| {
                Ok(Observation {
                    at_unix: r.get(0)?,
                    state: STATES[r.get::<_, usize>(1)?],
                    samples: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use popcorn_core::QuietWindow;
    #[test]
    fn weeks_and_quiet() {
        let now = Utc.with_ymd_and_hms(2026, 1, 5, 12, 0, 0).unwrap();
        let schedule = QuietHoursSchedule {
            windows: vec![QuietWindow {
                day_of_week: 0,
                start_minute: 780,
                end_minute: 840,
            }],
            manual_pause: None,
        };
        let mut data = vec![];
        for i in 0..3 {
            data.push(Observation {
                at_unix: now.timestamp() - i * 7 * DAY,
                state: if i == 0 {
                    AvailabilityState::Offered
                } else {
                    AvailabilityState::Paused
                },
                samples: 12,
            });
            let f = AvailabilityForecast::new(now, schedule.clone(), &data);
            let s = f.forecast_for_horizon(0);
            assert_eq!(s.observed_weeks, i as usize + 1);
            assert_eq!(s.coverage_fraction, (i + 1) as f64 / 8.);
            if i < 2 {
                assert_eq!(s.probability, None)
            } else {
                assert!(s.probability.unwrap() > 1. / 3.)
            }
            assert_eq!(f.forecast_for_horizon(3600).probability, Some(0.));
            assert_eq!(f.build_7x24_heatmap()[0][12], s);
            assert_eq!(
                f.build_7x12_mobile_heatmap()[0][6].probability,
                s.probability.map(|p| p / 2.)
            );
        }
    }
}
