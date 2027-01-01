#[cfg(unix)]
use crate::probe;
use chrono::{DateTime, Local, Utc};
use popcorn_core::{QuietHoursSchedule, SharingProfile, WorkloadKind};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivitySnapshot {
    pub idle_seconds: u64,
    pub on_ac_power: bool,
    pub battery_percent: Option<u8>,
    pub thermal_veto: bool,
    pub fullscreen_app_active: bool,
    pub game_mode_active: bool,
    pub watchlist_hit: Option<String>,
    pub observed_at_unix: i64,
}
pub trait ActivityMonitor: Send + Sync {
    fn snapshot(&self) -> ActivitySnapshot;
}
pub struct MockActivityMonitor(pub ActivitySnapshot);
impl ActivityMonitor for MockActivityMonitor {
    fn snapshot(&self) -> ActivitySnapshot {
        self.0.clone()
    }
}
pub struct OsActivityMonitor {
    pub app_watchlist: Vec<String>,
}
impl Default for OsActivityMonitor {
    fn default() -> Self {
        Self {
            app_watchlist: [
                "Blender",
                "Adobe Premiere",
                "OBS",
                "obs64",
                "Minecraft",
                "Fortnite",
                "cs2",
                "Cyberpunk2077",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}
impl ActivityMonitor for OsActivityMonitor {
    /// Blocking OS sample. Run on a blocking thread outside the inference loop.
    fn snapshot(&self) -> ActivitySnapshot {
        let mut sample = ActivitySnapshot {
            observed_at_unix: Utc::now().timestamp(),
            ..Default::default()
        };
        let Ok(mut sys) = System::new() else {
            sample.observed_at_unix = i64::MIN;
            return sample;
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing(),
        );
        sample.watchlist_hit = self
            .app_watchlist
            .iter()
            .find(|app| {
                let key = app.to_lowercase();
                !key.is_empty()
                    && sys.processes().values().any(|p| {
                        let name = p.name().to_string_lossy().to_lowercase();
                        name.trim_end_matches(".exe") == key || name.starts_with(&format!("{key} "))
                    })
            })
            .cloned();
        #[cfg(target_os = "macos")]
        {
            sample.fullscreen_app_active = fullscreen_window();
            let hid = probe("ioreg", &["-r", "-c", "IOHIDSystem", "-d", "1"]);
            let idle = hid.as_deref().and_then(|s| {
                s.split_once("\"HIDIdleTime\" = ")?
                    .1
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            });
            if let Some(ns) = idle {
                sample.idle_seconds = ns / 1_000_000_000
            } else {
                sample.observed_at_unix = i64::MIN
            }
            let batt = probe("pmset", &["-g", "batt"]).unwrap_or_default();
            sample.on_ac_power = batt.contains("AC Power");
            sample.battery_percent = batt
                .split_once('%')
                .and_then(|(s, _)| s.split_whitespace().last()?.parse().ok());
            if let Some(therm) = probe("pmset", &["-g", "therm"]) {
                sample.thermal_veto = therm.lines().any(|line| {
                    let Some((key, n)) = line.split_once('=') else {
                        return false;
                    };
                    let Ok(n) = n.trim().parse::<u32>() else {
                        return false;
                    };
                    if key.contains("Speed_Limit") || key.contains("Scheduler_Limit") {
                        n < 100
                    } else {
                        key.to_lowercase().contains("warning") && n > 0
                    }
                });
            }
        }
        #[cfg(target_os = "linux")]
        linux_snapshot(&mut sample);
        #[cfg(windows)]
        windows_snapshot(&mut sample);
        sample
    }
}

#[cfg(target_os = "linux")]
fn linux_snapshot(s: &mut ActivitySnapshot) {
    s.thermal_veto = thermal_veto(std::path::Path::new("/sys/class/thermal"));
    let mut battery = false;
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let read = |key: &str| {
                std::fs::read_to_string(entry.path().join(key))
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            if read("scope") == "Device" {
                continue;
            }
            if read("type") == "Battery" {
                battery = true;
                if let Ok(n) = read("capacity").parse::<u8>() {
                    s.battery_percent = Some(n.min(s.battery_percent.unwrap_or(100)))
                }
            } else {
                s.on_ac_power |= read("online") == "1"
            }
        }
        s.on_ac_power |= !battery;
    }
    s.game_mode_active =
        probe("gamemoded", &["-s"]).is_some_and(|v| v.to_lowercase().contains("is active"));
    let ms = if std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland")
    {
        // Compositors exposing a focused-window query can report fullscreen
        // without capturing window contents.
        if let Some(window) = probe("hyprctl", &["activewindow", "-j"])
            .and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
        {
            s.fullscreen_app_active = window["fullscreen"].as_u64().is_some_and(|n| n > 0);
        }
        probe(
            "gdbus",
            &[
                "call",
                "--session",
                "--dest",
                "org.gnome.Mutter.IdleMonitor",
                "--object-path",
                "/org/gnome/Mutter/IdleMonitor/Core",
                "--method",
                "org.gnome.Mutter.IdleMonitor.GetIdletime",
                "--timeout",
                "1",
            ],
        )
        .and_then(|v| {
            v.split_once("uint64 ")?
                .1
                .split(',')
                .next()?
                .parse::<u64>()
                .ok()
        })
    } else {
        if let Some(active) = probe("xprop", &["-root", "_NET_ACTIVE_WINDOW"])
            && let Some(id) = active
                .split_whitespace()
                .last()
                .filter(|id| id.starts_with("0x") && *id != "0x0")
        {
            s.fullscreen_app_active = probe("xprop", &["-id", id, "_NET_WM_STATE"])
                .is_some_and(|v| v.contains("_NET_WM_STATE_FULLSCREEN"));
        }
        probe("xprintidle", &[]).and_then(|v| v.parse().ok())
    };
    if let Some(ms) = ms {
        s.idle_seconds = ms / 1000
    } else {
        s.observed_at_unix = i64::MIN
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreemptionUrgency {
    None,
    GentleWake { grace_secs: u64 },
    ImmediateHardReap { reason: &'static str },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eligibility {
    pub eligible: bool,
    pub urgency: PreemptionUrgency,
    pub quiet_in_s: Option<u64>,
}
pub type EligibilityDecision = Eligibility;
impl Eligibility {
    pub fn can_admit(&self, estimated_secs: u64) -> bool {
        self.eligible && self.quiet_in_s.is_none_or(|s| s > 0 && estimated_secs <= s)
    }
}
pub struct EligibilityEvaluator {
    pub profile: SharingProfile,
    pub schedule: QuietHoursSchedule,
    pub manual_enabled: bool,
    pub stop_now: bool,
    pub ac_only: bool,
    pub idle_threshold_secs: u64,
    pub bump_secs: u64,
    pub cooldown_secs: i64,
    pub freshness_secs: i64,
    pub llm_gentle_grace_secs: u64,
    pub image_gentle_grace_secs: u64,
    active: bool,
    bump: Option<i64>,
    ignored_input: Option<i64>,
    cool_until: i64,
}
impl Default for EligibilityEvaluator {
    fn default() -> Self {
        Self::new(SharingProfile::Auto)
    }
}
impl EligibilityEvaluator {
    pub fn new(profile: SharingProfile) -> Self {
        Self {
            profile,
            schedule: Default::default(),
            manual_enabled: false,
            stop_now: false,
            ac_only: true,
            idle_threshold_secs: 300,
            bump_secs: 3,
            cooldown_secs: 120,
            freshness_secs: 5,
            llm_gentle_grace_secs: WorkloadKind::ChatCompletions
                .default_gentle_wake_grace_seconds(),
            image_gentle_grace_secs: WorkloadKind::ImageGeneration
                .default_gentle_wake_grace_seconds(),
            active: false,
            bump: None,
            ignored_input: None,
            cool_until: i64::MIN,
        }
    }
    pub fn is_paused(&self) -> bool {
        !self.active || self.bump.is_some()
    }
    pub fn can_admit_at(&self, now: i64, estimated_secs: u64) -> bool {
        !self.is_paused()
            && !self.stop_now
            && DateTime::from_timestamp(now, 0).is_some_and(|dt| {
                self.schedule
                    .can_admit_at_tz(dt.with_timezone(&Local), estimated_secs)
                    .is_ok()
            })
    }
    pub fn evaluate(&mut self, s: &ActivitySnapshot, now: i64, kind: WorkloadKind) -> Eligibility {
        let quiet_in_s = DateTime::from_timestamp(now, 0).map_or(Some(0), |dt| {
            let local = dt.with_timezone(&Local);
            if self.schedule.is_quiet_at_tz(local) {
                Some(0)
            } else {
                self.schedule.seconds_until_quiet_tz(local)
            }
        });
        let auto = self.profile == SharingProfile::Auto;
        let veto = if self.stop_now || self.schedule.is_manually_paused_at(now) {
            Some("manual_pause")
        } else if quiet_in_s == Some(0) {
            Some("quiet_hours")
        } else if s.thermal_veto {
            Some("thermal")
        } else if s.fullscreen_app_active || s.game_mode_active {
            Some("fullscreen_game")
        } else if s.watchlist_hit.is_some() {
            Some("watchlist")
        } else if self.profile == SharingProfile::Manual && !self.manual_enabled {
            Some("manual")
        } else if auto
            && (!(0..=self.freshness_secs).contains(&now.saturating_sub(s.observed_at_unix))
                || s.observed_at_unix == i64::MIN)
        {
            Some("stale_activity")
        } else if auto && self.ac_only && !s.on_ac_power {
            Some("battery")
        } else {
            None
        };
        if let Some(reason) = veto {
            if self.active {
                self.cool_until = now.saturating_add(self.cooldown_secs)
            }
            self.active = false;
            self.ignored_input = None;
            self.bump = None;
            return Eligibility {
                eligible: false,
                urgency: PreemptionUrgency::ImmediateHardReap { reason },
                quiet_in_s,
            };
        }
        let mut urgency = PreemptionUrgency::None;
        let last_input = now.saturating_sub(i64::try_from(s.idle_seconds).unwrap_or(i64::MAX));
        if !auto || (s.idle_seconds >= self.idle_threshold_secs && now >= self.cool_until) {
            self.active = true;
            self.bump = None;
            self.ignored_input = None;
        } else if self.active && self.ignored_input.is_none_or(|t| last_input > t) {
            // Close admissions during the filter. A single input followed by silence
            // preserves the warm model, while sustained input drains it.
            let start = *self.bump.get_or_insert(now);
            if now.saturating_sub(start).max(0) as u64 >= self.bump_secs {
                self.bump = None;
                if self.bump_secs == 0 || s.idle_seconds < self.bump_secs {
                    self.active = false;
                    self.cool_until = now.saturating_add(self.cooldown_secs);
                    urgency = PreemptionUrgency::GentleWake {
                        grace_secs: if kind == WorkloadKind::ImageGeneration {
                            self.image_gentle_grace_secs
                        } else {
                            self.llm_gentle_grace_secs
                        },
                    };
                } else {
                    self.ignored_input = Some(last_input);
                }
            }
        }
        Eligibility {
            eligible: self.can_admit_at(now, 0),
            urgency,
            quiet_in_s,
        }
    }
}

/// Bounds-only heuristic. Do not request window titles, captures or input events.
#[cfg(target_os = "macos")]
fn fullscreen_window() -> bool {
    use std::ffi::c_void;
    type Ref = *const c_void;
    #[repr(C)]
    #[derive(Default, PartialEq)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(options: u32, relative: u32) -> Ref;
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> Rect;
        fn CGRectMakeWithDictionaryRepresentation(dict: Ref, rect: *mut Rect) -> bool;
        static kCGWindowBounds: Ref;
        static kCGWindowLayer: Ref;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: Ref) -> isize;
        fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
        fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
        fn CFNumberGetValue(number: Ref, kind: isize, value: *mut i32) -> bool;
        fn CFRelease(value: Ref);
    }
    // SAFETY: the owned array keeps each window dictionary and its borrowed
    // values alive. Only read documented layer (CFNumber) and bounds (CFDictionary).
    unsafe {
        let mut displays = [0; 16];
        let mut count = 0;
        if CGGetActiveDisplayList(displays.len() as u32, displays.as_mut_ptr(), &mut count) != 0 {
            return false;
        }
        let windows = CGWindowListCopyWindowInfo(1 | 16, 0); // on screen, excluding desktop elements
        if windows.is_null() {
            return false;
        }
        let found = (0..CFArrayGetCount(windows)).any(|i| {
            let window = CFArrayGetValueAtIndex(windows, i);
            let layer = CFDictionaryGetValue(window, kCGWindowLayer);
            let bounds = CFDictionaryGetValue(window, kCGWindowBounds);
            let mut level = 0;
            let mut rect = Rect::default();
            !layer.is_null()
                && !bounds.is_null()
                && CFNumberGetValue(layer, 3, &mut level)
                && level == 0
                && CGRectMakeWithDictionaryRepresentation(bounds, &mut rect)
                && displays
                    .iter()
                    .take(count as usize)
                    .any(|&id| rect == CGDisplayBounds(id))
        });
        CFRelease(windows);
        found
    }
}

#[cfg(any(test, target_os = "linux"))]
fn thermal_veto(root: &std::path::Path) -> bool {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("thermal_zone")
                && std::fs::read_to_string(entry.path().join("temp"))
                    .ok()
                    .and_then(|s| s.trim().parse::<i64>().ok())
                    .is_some_and(|mc| mc >= 90000)
        })
}

#[cfg(any(test, windows))]
fn idle_ticks(now: u32, last: u32) -> u64 {
    u64::from(now.wrapping_sub(last)) / 1000
}

#[cfg(windows)]
fn windows_snapshot(s: &mut ActivitySnapshot) {
    #[repr(C)]
    struct LastInput {
        size: u32,
        tick: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Power {
        ac: u8,
        flags: u8,
        percent: u8,
        status: u8,
        remaining: u32,
        full: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(info: *mut LastInput) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
        fn GetSystemPowerStatus(power: *mut Power) -> i32;
    }
    let mut input = LastInput {
        size: std::mem::size_of::<LastInput>() as u32,
        tick: 0,
    };
    let mut power = Power::default();
    // SAFETY: both output pointers refer to live, correctly sized Win32 structs.
    unsafe {
        if GetLastInputInfo(&mut input) != 0 {
            s.idle_seconds = idle_ticks(GetTickCount(), input.tick);
        } else {
            s.observed_at_unix = i64::MIN;
        }
        if GetSystemPowerStatus(&mut power) != 0 {
            s.on_ac_power = power.ac == 1;
            s.battery_percent = (power.percent <= 100).then_some(power.percent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn platform_signals() {
        assert_eq!(idle_ticks(500, u32::MAX - 1499), 2);
        let dir = tempfile::tempdir().unwrap();
        let zone = dir.path().join("thermal_zone2");
        std::fs::create_dir(&zone).unwrap();
        for (value, expected) in [("89999", false), ("90000\n", true)] {
            std::fs::write(zone.join("temp"), value).unwrap();
            assert_eq!(thermal_veto(dir.path()), expected);
        }
    }
}
