# Changelog

## [2.1.0] - 2026-12-26

- Added eight pixel mascot animations and activity themes across the floating HUD and desktop dashboard.
- The mascot now loops while the HUD is visible and pauses when the HUD is hidden or system motion is reduced.
- Added an animation gallery in HUD settings. Each preview lasts ten seconds, then returns to the current activity.
- On Windows, sprite updates redraw only the mascot region between telemetry updates. Workload detection also skips catalog lookups for ineligible apps.

## [2.0.0] - 2026-12-26

### Added
- **Cross-platform Tauri v2 + Rust backend**: Native telemetry adapters for **Windows (Desktop & Laptop)**, **Linux (Desktop & Laptop)**, and **macOS (Apple Silicon & Intel)**.
- **Laptop Power & Battery Model**:
  - Windows: `GetSystemPowerStatus` + `IOCTL_BATTERY_QUERY_STATUS` real mW battery discharge & charge sensors, plus built-in eDP panel modeling.
  - Linux: `/sys/class/powercap/intel-rapl*`, `/sys/class/power_supply/BAT*`, `libnvidia-ml.so.1`, AMD/Intel DRM `hwmon`, `powerprofilesctl`, and XDG autostart.
  - macOS: `ioreg -rw0 -c AppleSmartBattery` (battery mW + Apple Silicon `SystemPowerIn`), `sysctl`, `ps`, `lsappinfo`, `pmset`, and LaunchAgent autostart.
- **Inheritable UI Bundle (`src/ui/`)**: Unified Portal `Popover` & `Select` (with icons, colors, Vietnamese typeahead, keyboard nav), spring `Switch`, `SegmentedControl`, `Button`, `ChoiceChip`, `Modal`, `MotionPrimitives`, shared `UI_ICONS` registry, and `UiScope` CSS variable inheritance.
- **EVN Tariff & Forecasting**: Vietnam EVN 5-tier (QĐ 2892), 6-tier (QĐ 1279), and fixed-rate billing with exact calendar billing cycles and counterfactual 5-bucket savings calibration.
- **Per-App & Category Analytics**: Interactive donut chart with drill-down, live CPU/GPU/RAM watt attribution, custom app category overrides, and daily calendar history.
- **Optional LAN Smart Plug Override**: Supports Shelly Gen2/Gen3, TP-Link Tapo P110/P115, Tasmota, and Home Assistant HTTP JSON endpoints.
- **Automated Multi-OS GitHub Actions CI & Releases**: Builds installers and binaries for Windows (`.exe` NSIS + Portable `.exe`), macOS (Universal `.dmg`), and Linux (`.deb` + `.AppImage`).
