# Changelog

## [2.2.0] - 2026-12-29

### Added
- **Smart Power & Idle Automation (`Tự tắt màn hình thông minh & Chuỗi tự động nghỉ`)**:
  - Custom integer idle timeouts (`1–1440` min) with 4 workload profiles (`Mặc định`, `Game`, `Render`, `AI`) and per-app stage overrides.
  - Per-app Windows keep-awake detection (WASAPI audio, WinRT GSMTC, presentation windows, non-game video decode), quick keep-awake one-shot timer (`30m / 1h / 2h / custom`), and weekly Keep-Awake Timetable (`KeepAwakeTimetable`).
  - Staged `Monitor Off -> Sleep -> Shutdown` relative timeline with `DisplayBlocker` vs `SystemBlocker` isolation, XInput analog deadzone filtering, S3/S0ix `CallNtPowerInformation` capability detection, non-forced `shutdown.exe /s /t 0`, 60s/120s cancel/snooze countdown, and safe Dry-Run diagnostic mode.
- **In-App Interactive Tutorial & HUD Guide (`Hướng dẫn sử dụng & HUD`)**:
  - Non-blocking Vietnamese walkthrough shown once on fresh installation and never repeated on subsequent launches.
  - Direct lesson-by-lesson replay inside **Cài đặt → Hướng dẫn** covering Overview, Apps & Hardware, Smart Power, Windows/macOS/Linux HUD controls (`Ctrl+Shift+W`, `Alt+Click`, drag, `340–540 px` scroll), and notifications.
- **Native Windows Mascot Notice Rework & Soft Audio (`src-tauri/src/hud/windows/notice/`)**:
  - Bottom-right corner-peeking half-body pixel mascot holding/wavering a pixel-art notice board, paired with soft synthesized click-free PCM chime/audio (`sfx.rs`).
- **Math Proof Guardrail (`npm run verify:math`)**:
  - Three-layer verification gate combining Z3 SMT universal proofs (`tests/mathProofs.z3.test.ts`), `fast-check` property & cross-engine parity suites (`tests/mathProperties.test.ts`), and Rust math guardrail tests (`src-tauri/src/math_guardrail_tests.rs`).

### Fixed & Improved
- **Budget Card & App/Hardware Energy Reconciliation**:
  - Decoupled `Hạn mức hôm nay` electricity bar/percentage status from secondary daily time or monthly caps (`Vượt giờ dùng` / `Vượt kỳ này`).
  - Reconciled per-app dynamic CPU/GPU attribution (`Điện ứng dụng`) against `Màn hình, hệ thống & nền` and `Tổng cả máy` across `AppsView`, `AppCategoryChart`, and `HardwareView`.
- **Smart Power Profile Editor UX (`PowerBudgetView.tsx`)**:
  - Fixed-column CSS container-query grid (`@[440px]`), consistent `36×36` preset triggers, WCAG-compliant `switchTrackOff`/`switchTrackOn` contrast, decoupled global `GuardSwitches` (`Áp dụng ngay`), Option A safe capability unlock shortcuts, and draft-preserving async saves.
- **Sleep Energy & SRUM Accounting**:
  - Separated S3 vs S0ix sleep power modeling, battery vs AC sleep handling, and smart plug counter gap reconciliation.
- **Enterprise Server Hardening**:
  - Added TOTP 2FA, device-scoped Admin OTP unenroll protection, brute-force lockout, and excluded `unenrolled` devices from active fleet progressive rate calculation in `listDevices`.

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
