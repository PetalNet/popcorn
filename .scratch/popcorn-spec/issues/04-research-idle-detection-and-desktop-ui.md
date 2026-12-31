# Evaluate cross-platform idle detection and low-memory desktop UI stacks for Rust

Type: research
Status: resolved

## Question

Popcorn must stay ultra-memory-efficient across Linux (X11 + Wayland), macOS, and Windows, detect when a Member is actively using their machine or launches a GPU-heavy app (e.g., gaming, video editing), and provide a friendly non-CLI desktop UI / tray experience.

Investigate against primary sources:
1. **Cross-platform idle & activity detection in Rust/OS APIs**:
   - Keyboard/mouse idle time across Windows (`GetLastInputInfo`), macOS (`CGEventSourceSecondsSinceLastEventType` / IOKit `HIDIdleTime`), Linux X11 (`XScreenSaverQueryInfo`), and Wayland (`ext-idle-notify-v1` / GNOME Mutter / KDE portals) — including sandboxing/permission gotchas (e.g., macOS Accessibility/Input Monitoring, Wayland compositor restrictions).
   - Detecting fullscreen / gaming / GPU-intensive apps (Windows `SHQueryUserNotificationState` + DXGI/NVML/PDH GPU util, macOS `IOAccelerator`/Metal/PowerMetrics, Linux DRM/sysfs/NVML/GameMode) and battery/power state.
2. **Desktop UI + system tray stack paired with a Rust daemon**:
   - Compare Tauri v2, `egui` / `eframe`, `iced`, `Slint`, and native system tray (`tray-icon`) + on-demand local web UI served by the daemon.
   - Compare idle RAM footprint (tray-only vs window open), binary size, macOS/Windows/Linux packaging ergonomics, and whether the UI can exit completely while the daemon stays resident.

## Answer

Run the Rust **Node inside the Member's graphical session** (required for desktop idle/fullscreen signals), require fresh idle evidence before sharing, preempt on renewed activity or GPU pressure, and pair with an **optional native `tray-icon` helper + on-demand local web UI** (evaluating **Slint** as the first self-contained native window alternative).

- **Cross-platform idle detection**: Windows, macOS, and Linux X11 expose elapsed input time directly; Wayland reports idle/resumed events for a configured threshold (`ext-idle-notify-v1`), requiring separate GNOME/KDE fallbacks.
- **Fullscreen & GPU contention**: Fullscreen and Linux GameMode are strong pause triggers, while windowed games and video editors require GPU utilization checks; where aggregate GPU telemetry cannot distinguish competing apps from Popcorn's own inference, fail safe (disable automatic GPU sharing if the Member requires that guarantee).
- **UI lifecycle & memory**: Separating the `tray-icon` helper + on-demand local web UI lets the UI exit completely to zero RAM while the Node daemon continues enforcing Quiet Hours and serving Collectives; benchmark real tray-only vs open-window RSS/PSS/`phys_footprint` before locking final memory budgets.

**Full report**: [04-idle-detection-and-desktop-ui.md](../../../docs/research/04-idle-detection-and-desktop-ui.md) (branch `research/idle-detection-and-desktop-ui`).
