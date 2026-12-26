//! Cross-platform hardware & process telemetry dispatcher.
//! - Windows (`windows.rs`): PDH RAPL/EMI, NVML, DXGI, DDC/CI, XInput, PawnIO thermal,
//!   and Windows Laptop Battery IOCTL (`IOCTL_BATTERY_QUERY_STATUS`).
//! - Linux (`linux.rs`): `/sys/class/powercap/intel-rapl*`, `/sys/class/power_supply/BAT*`,
//!   NVML (`libnvidia-ml.so.1`) + AMD/Intel DRM hwmon, `/proc/*` attribution, `powerprofilesctl`.
//! - macOS (`macos.rs`): `ioreg -rw0 -c AppleSmartBattery` (SystemPowerIn / battery mW),
//!   `sysctl`, `ps`, `lsappinfo` foreground app, `system_profiler`, `pmset`.

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
