//! Adapt the Node's measured values and forecasts without mixing in sample data.
use crate::state::{Run, Usage};
use chrono::Local;
use popcorn_core::QuietHoursSchedule;
use serde_json::Value;

pub fn run(v: &Value) -> Option<Run> {
    let mut r: Run = serde_json::from_value(v.clone()).ok()?;
    if r.harness.is_empty() {
        r.harness = "AI tool".into();
    }
    let number = |key: &str| v[key].as_u64().map_or("—".into(), |n| n.to_string());
    if v["metrics"].is_null() {
        r.metrics = [
            v["tok_s"]
                .as_f64()
                .map_or("—".into(), |n| format!("{n:.1} tok/s")),
            number("tokens_out"),
            v["elapsed_s"].as_f64().map_or("—".into(), |secs| {
                format!("{:02}:{:02}", secs as u64 / 60, secs as u64 % 60)
            }),
            number("wait_slot"),
        ];
    }
    if let (Some(total), Some(used), Some(reserve)) = (
        v["vram_total_bytes"].as_u64(),
        v["vram_used_bytes"].as_u64(),
        v["vram_reserve_bytes"].as_u64(),
    ) {
        let used = used.min(total);
        let reserve = reserve.min(total - used);
        r.vram = [used, 0, total - used - reserve, reserve].map(|n| n as f32 / 1073741824.);
        r.combined = true;
    }
    Some(r)
}

// Skip individual incomplete records without losing the totals and legacy history.
pub fn recent_runs<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<crate::state::RecentRun>, D::Error> {
    use serde::Deserialize;
    let rows = Value::deserialize(d)?;
    Ok(rows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| serde_json::from_value::<crate::state::RecentRun>(row.clone()).ok())
        .filter(|r| !r.role.is_empty() && !r.model_id.is_empty() && r.ended_at_unix > 0)
        .collect())
}
pub fn usage(v: Value, status: &Value) -> Usage {
    let mut u: Usage = serde_json::from_value(v.clone()).unwrap_or_default();
    // The same Forecast implementation used by the daemon yields Some(0) only
    // for closed hours when supplied with an empty observation history.
    if let Ok(grid) = serde_json::from_value::<[[Option<u8>; 24]; 7]>(v["heatmap"].clone()) {
        let schedule =
            QuietHoursSchedule::parse_fail_closed(&status["quiet_hours"].to_string(), None);
        let quiet = popcorn_store::AvailabilityForecast::new(Local::now(), schedule, &[])
            .build_7x24_heatmap();
        u.hours = Some(std::array::from_fn(|d| {
            std::array::from_fn(|h| {
                if quiet[d][h].probability.is_some() {
                    return 4;
                }
                match grid[d][h] {
                    None => 5,
                    Some(0) => 0,
                    Some(1..=33) => 1,
                    Some(34..=66) => 2,
                    Some(_) => 3,
                }
            })
        }));
    }
    u
}
#[test]
fn coverage_is_distinct_from_quiet() {
    use serde_json::json;
    let mut heat = [[None; 24]; 7];
    heat[0][2] = Some(88);
    let status = json!({"quiet_hours":{"windows":[{"day_of_week":0,"start_minute":0,"end_minute":60}],"manual_pause":null}});
    let u = usage(json!({"heatmap":heat}), &status);
    assert_eq!(&u.hours.unwrap()[0][0..3], &[4, 5, 3]);
    assert_eq!(
        usage(json!({"heatmap":heat}), &Value::Null).hours.unwrap()[1][1],
        4
    );
}

impl Usage {
    pub fn has_forecast(&self) -> bool {
        self.hours
            .as_ref()
            .is_some_and(|grid| grid.iter().flatten().any(|v| matches!(v, 1..=3)))
    }
    pub fn has_daily(&self) -> bool {
        self.days
            .as_ref()
            .is_some_and(|days| days.iter().flatten().any(|v| *v > 0.))
    }
}
#[test]
fn empty_grids_and_partial_recent_runs() {
    use serde_json::json;
    let u = usage(
        json!({"hours":([[0;24];7]),"days":([[0,0];7]),"recent":["legacy"],"recent_runs":[null,{"model_id":"q","role":"provider","provider_alias":null,"consumer_alias":"Alex","ended_at_unix":100,"compute_seconds":34}]}),
        &Value::Null,
    );
    assert!(!u.has_forecast() && !u.has_daily());
    assert_eq!(u.recent_runs.len(), 1);
    assert_eq!(u.recent_runs[0].consumer_alias.as_deref(), Some("Alex"));
    assert_eq!(u.recent, ["legacy"]);
}
