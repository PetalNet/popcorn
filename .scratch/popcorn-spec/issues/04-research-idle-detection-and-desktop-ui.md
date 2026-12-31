# Evaluate cross-platform idle detection and low-memory desktop UI stacks for Rust

Type: research
Status: open

## Question

Popcorn must stay ultra-memory-efficient across Linux (X11 + Wayland), macOS, and Windows, detect when a Member is actively using their machine or launches a GPU-heavy app (e.g., gaming, video editing), and provide a friendly non-CLI desktop UI / tray experience.

Investigate against primary sources:
1. **Cross-platform idle & activity detection in Rust/OS APIs**:
   - Keyboard/mouse idle time across Windows (`GetLastInputInfo`), macOS (`CGEventSourceSecondsSinceLastEventType` / IOKit `HIDIdleTime`), Linux X11 (`XScreenSaverQueryInfo`), and Wayland (`ext-idle-notify-v1` / GNOME Mutter / KDE portals) — including sandboxing/permission gotchas (e.g., macOS Accessibility/Input Monitoring, Wayland compositor restrictions).
   - Detecting fullscreen / gaming / GPU-intensive apps (Windows `SHQueryUserNotificationState` + DXGI/NVML/PDH GPU util, macOS `IOAccelerator`/Metal/PowerMetrics, Linux DRM/sysfs/NVML/GameMode) and battery/power state.
2. **Desktop UI + system tray stack paired with a Rust daemon**:
   - Compare Tauri v2, `egui` / `eframe`, `iced`, `Slint`, and native system tray (`tray-icon`) + on-demand local web UI served by the daemon.
   - Compare idle RAM footprint (tray-only vs window open), binary size, macOS/Windows/Linux packaging ergonomics, and whether the UI can exit completely while the daemon stays resident.
