//! Package-aware MSIX / Microsoft Store runtime helpers.
//!
//! All functions cleanly detect whether the process is running with MSIX
//! Package Identity (`GetCurrentPackageFamilyName`) so unpackaged GitHub
//! builds (NSIS / Portable) keep 100% of their existing HKCU Run, protocol,
//! Enterprise, authenticated LAN plug, and elevated SRUM behavior unchanged.

pub const UNPACKAGED_AUMID: &str = "com.wattpulse.pcenergy";
pub const STORE_APP_ID: &str = "WattPulse";
pub const STORE_STARTUP_TASK_ID: &str = "WattPulseStartup";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackagedStartupState {
    Enabled,
    EnabledByPolicy,
    Disabled,
    DisabledByUser,
    DisabledByPolicy,
    Unavailable,
}

impl PackagedStartupState {
    pub fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled | Self::EnabledByPolicy)
    }

    pub fn is_blocked_by_system(self) -> bool {
        matches!(self, Self::DisabledByUser | Self::DisabledByPolicy)
    }
}

/// Packaged Store builds MUST NEVER call `RequestEnableAsync` automatically at startup.
pub fn should_sync_startup_on_boot(is_packaged: bool) -> bool {
    !is_packaged
}

/// Computes `(action_to_run, expected_enabled)` for packaged `StartupTask` transitions.
/// `EnabledByPolicy` cannot be disabled by the app, so `Some(false)` is a no-op returning `true`.
pub fn resolve_packaged_startup_transition(
    startup_patch: Option<bool>,
    current_state: PackagedStartupState,
) -> (Option<bool>, bool) {
    match startup_patch {
        None => (None, current_state.is_enabled()),
        Some(true) => match current_state {
            PackagedStartupState::Disabled => (Some(true), true),
            PackagedStartupState::Enabled | PackagedStartupState::EnabledByPolicy => (None, true),
            PackagedStartupState::DisabledByUser
            | PackagedStartupState::DisabledByPolicy
            | PackagedStartupState::Unavailable => (None, false),
        },
        Some(false) => match current_state {
            PackagedStartupState::Enabled => (Some(false), false),
            PackagedStartupState::EnabledByPolicy => (None, true),
            PackagedStartupState::Disabled
            | PackagedStartupState::DisabledByUser
            | PackagedStartupState::DisabledByPolicy
            | PackagedStartupState::Unavailable => (None, false),
        },
    }
}

/// Store-only Option A (Consumer-first): Enterprise enrollment/heartbeat/admin portal is
/// fail-closed in MSIX Store builds until full TLS + DPAPI + consent compliance is implemented.
pub fn is_enterprise_allowed(is_packaged: bool) -> bool {
    !is_packaged
}

pub fn store_enterprise_disabled_message() -> &'static str {
    "Bản Microsoft Store hiện chỉ hỗ trợ chế độ Cá nhân (đã tắt tính năng Enterprise)."
}

/// Keeps inherited SQLite DB untouched on disk while forcing packaged Store UI/memory into personal mode.
pub fn effective_app_mode_for_ui(is_packaged: bool, persisted_mode: &str) -> String {
    if is_packaged {
        "personal".to_string()
    } else {
        persisted_mode.to_string()
    }
}

/// Returns the current Package Family Name if running inside an MSIX package,
/// or `None` when running unpackaged (NSIS / Portable / dev) or on non-Windows.
#[cfg(target_os = "windows")]
pub fn current_package_family_name() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;

    let mut len: u32 = 0;
    let first = unsafe { GetCurrentPackageFamilyName(&mut len, PWSTR::null()) };
    if first != ERROR_INSUFFICIENT_BUFFER || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let second = unsafe { GetCurrentPackageFamilyName(&mut len, PWSTR(buf.as_mut_ptr())) };
    if second != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let name = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if name.is_empty() {
        None
    } else {
        Some(name)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn current_package_family_name() -> Option<String> {
    None
}

pub fn detect_packaged_status_from_win32(win32_code: u32) -> bool {
    const ERROR_SUCCESS_CODE: u32 = 0;
    const ERROR_INSUFFICIENT_BUFFER_CODE: u32 = 122;
    const APPMODEL_ERROR_NO_PACKAGE_CODE: u32 = 15700;
    match win32_code {
        APPMODEL_ERROR_NO_PACKAGE_CODE => false,
        ERROR_SUCCESS_CODE | ERROR_INSUFFICIENT_BUFFER_CODE => true,
        // Fail closed on unexpected AppModel errors so packaged data/Enterprise guards stay active.
        _ => true,
    }
}

#[cfg(target_os = "windows")]
pub fn is_packaged_msix() -> bool {
    if cfg!(feature = "store-msix") {
        return true;
    }
    use windows::core::PWSTR;
    use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;

    let mut len: u32 = 0;
    let code = unsafe { GetCurrentPackageFamilyName(&mut len, PWSTR::null()) };
    detect_packaged_status_from_win32(code.0 as u32)
}

#[cfg(not(target_os = "windows"))]
pub fn is_packaged_msix() -> bool {
    cfg!(feature = "store-msix")
}

pub fn resolve_toast_aumid(package_family_name: Option<&str>, app_id: &str) -> String {
    match package_family_name {
        Some(pfn) if !pfn.trim().is_empty() => format!("{}!{}", pfn.trim(), app_id),
        _ => UNPACKAGED_AUMID.to_string(),
    }
}

/// Resolves the Windows data directory with strict Store isolation.
/// - Non-packaged builds keep `%APPDATA%\wattpulse\data` unchanged.
/// - Packaged Microsoft Store builds use `%LOCALAPPDATA%\Packages\<PFN>\LocalState\wattpulse\data`
///   so Store data stays isolated from legacy NSIS/portable data and survives Store upgrades.
/// - Packaged builds fail closed if package-private root cannot be resolved (never falls back to `%APPDATA%`).
pub fn resolve_windows_data_dir(
    is_packaged: bool,
    pfn: Option<&str>,
    local_appdata: Option<&str>,
    appdata: Option<&str>,
) -> Result<std::path::PathBuf, String> {
    if is_packaged {
        let pfn_clean = pfn
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "Không xác định được Package Family Name cho bản Microsoft Store; từ chối dùng thư mục %APPDATA% cũ.".to_string()
            })?;
        let local_root = local_appdata
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                "Không xác định được %LOCALAPPDATA% cho bản Microsoft Store; từ chối dùng thư mục %APPDATA% cũ.".to_string()
            })?;
        return Ok(std::path::PathBuf::from(local_root)
            .join("Packages")
            .join(pfn_clean)
            .join("LocalState")
            .join("wattpulse")
            .join("data"));
    }

    if let Some(dir) = appdata.map(str::trim).filter(|s| !s.is_empty()) {
        Ok(std::path::PathBuf::from(dir).join("wattpulse").join("data"))
    } else {
        Ok(std::path::PathBuf::from("data"))
    }
}

pub fn active_toast_aumid() -> String {
    let pfn = current_package_family_name();
    resolve_toast_aumid(pfn.as_deref(), STORE_APP_ID)
}

pub fn is_startup_activated(args: &[String], winrt_startup_kind: bool) -> bool {
    winrt_startup_kind || args.iter().any(|a| a.eq_ignore_ascii_case("--autostart"))
}

pub fn srum_uac_allowed(is_packaged: bool) -> bool {
    !is_packaged
}

pub fn store_srum_blocked_message() -> &'static str {
    "Bản Microsoft Store chạy ở quyền người dùng chuẩn nên không dùng đồng bộ SRUM qua UAC. Hãy dùng Đồng bộ nhanh."
}

#[cfg(target_os = "windows")]
pub fn is_winrt_startup_activation() -> bool {
    if !is_packaged_msix() {
        return false;
    }
    use windows::ApplicationModel::Activation::ActivationKind;
    use windows::ApplicationModel::AppInstance;
    let Ok(args) = AppInstance::GetActivatedEventArgs() else {
        return false;
    };
    args.Kind()
        .map(|k| k == ActivationKind::StartupTask)
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub fn is_winrt_startup_activation() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn map_winrt_startup_state(
    state: windows::ApplicationModel::StartupTaskState,
) -> PackagedStartupState {
    use windows::ApplicationModel::StartupTaskState;
    match state {
        StartupTaskState::Enabled => PackagedStartupState::Enabled,
        StartupTaskState::EnabledByPolicy => PackagedStartupState::EnabledByPolicy,
        StartupTaskState::Disabled => PackagedStartupState::Disabled,
        StartupTaskState::DisabledByUser => PackagedStartupState::DisabledByUser,
        StartupTaskState::DisabledByPolicy => PackagedStartupState::DisabledByPolicy,
        _ => PackagedStartupState::Unavailable,
    }
}

#[cfg(target_os = "windows")]
pub fn query_packaged_startup_state(task_id: &str) -> PackagedStartupState {
    if !is_packaged_msix() {
        return PackagedStartupState::Unavailable;
    }
    use windows::core::HSTRING;
    use windows::ApplicationModel::StartupTask;

    let Ok(task) = StartupTask::GetAsync(&HSTRING::from(task_id)).and_then(|op| op.get()) else {
        return PackagedStartupState::Unavailable;
    };
    task.State()
        .map(map_winrt_startup_state)
        .unwrap_or(PackagedStartupState::Unavailable)
}

#[cfg(not(target_os = "windows"))]
pub fn query_packaged_startup_state(_task_id: &str) -> PackagedStartupState {
    PackagedStartupState::Unavailable
}

#[cfg(target_os = "windows")]
pub fn sync_packaged_startup(task_id: &str, enabled: bool) -> Result<bool, String> {
    use windows::core::HSTRING;
    use windows::ApplicationModel::StartupTask;

    let task = StartupTask::GetAsync(&HSTRING::from(task_id))
        .and_then(|op| op.get())
        .map_err(|e| format!("StartupTask::GetAsync failed: {e}"))?;
    let current = task
        .State()
        .map(map_winrt_startup_state)
        .map_err(|e| format!("StartupTask::State failed: {e}"))?;

    let (action, expected_enabled) = resolve_packaged_startup_transition(Some(enabled), current);
    match action {
        Some(true) => {
            let next = task
                .RequestEnableAsync()
                .and_then(|op| op.get())
                .map(map_winrt_startup_state)
                .map_err(|e| format!("StartupTask::RequestEnableAsync failed: {e}"))?;
            Ok(next.is_enabled())
        }
        Some(false) => {
            task.Disable()
                .map_err(|e| format!("StartupTask::Disable failed: {e}"))?;
            let next = task
                .State()
                .map(map_winrt_startup_state)
                .map_err(|e| format!("StartupTask::State re-query failed: {e}"))?;
            Ok(next.is_enabled())
        }
        None => Ok(expected_enabled),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn sync_packaged_startup(_task_id: &str, _enabled: bool) -> Result<bool, String> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpackaged_process_reports_false_and_keeps_legacy_aumid_and_enterprise() {
        if !cfg!(feature = "store-msix") {
            assert!(!is_packaged_msix());
        } else {
            assert!(is_packaged_msix());
        }
        assert!(should_sync_startup_on_boot(false));
        assert!(is_enterprise_allowed(false));
        assert_eq!(
            effective_app_mode_for_ui(false, "enterprise_employee"),
            "enterprise_employee"
        );
        assert_eq!(resolve_toast_aumid(None, STORE_APP_ID), UNPACKAGED_AUMID);
        assert_eq!(resolve_toast_aumid(Some("   "), STORE_APP_ID), UNPACKAGED_AUMID);
    }

    #[test]
    fn packaged_process_formats_pfn_aumid_and_fails_closed_enterprise_and_srum() {
        let aumid = resolve_toast_aumid(Some("JustanITguy.WattPulse_abc123"), STORE_APP_ID);
        assert_eq!(aumid, "JustanITguy.WattPulse_abc123!WattPulse");
        assert!(!should_sync_startup_on_boot(true));
        assert!(!is_enterprise_allowed(true));
        assert_eq!(
            effective_app_mode_for_ui(true, "enterprise_employee"),
            "personal"
        );
        assert_eq!(
            effective_app_mode_for_ui(true, "enterprise_admin"),
            "personal"
        );
        assert_eq!(effective_app_mode_for_ui(true, "unset"), "personal");
        assert!(srum_uac_allowed(false));
        assert!(!srum_uac_allowed(true));
    }

    #[test]
    fn startup_activation_detects_both_cli_flag_and_winrt_startup_kind() {
        assert!(!is_startup_activated(&["WattPulse.exe".into()], false));
        assert!(is_startup_activated(
            &["WattPulse.exe".into(), "--autostart".into()],
            false
        ));
        assert!(is_startup_activated(&["WattPulse.exe".into()], true));
    }

    #[test]
    fn packaged_startup_transitions_respect_policy_and_system_disable() {
        assert_eq!(
            resolve_packaged_startup_transition(None, PackagedStartupState::Disabled),
            (None, false)
        );
        assert_eq!(
            resolve_packaged_startup_transition(None, PackagedStartupState::DisabledByUser),
            (None, false)
        );
        assert_eq!(
            resolve_packaged_startup_transition(None, PackagedStartupState::Enabled),
            (None, true)
        );
        assert_eq!(
            resolve_packaged_startup_transition(Some(true), PackagedStartupState::Disabled),
            (Some(true), true)
        );
        assert_eq!(
            resolve_packaged_startup_transition(Some(true), PackagedStartupState::DisabledByUser),
            (None, false)
        );
        assert_eq!(
            resolve_packaged_startup_transition(Some(true), PackagedStartupState::DisabledByPolicy),
            (None, false)
        );
        assert_eq!(
            resolve_packaged_startup_transition(Some(false), PackagedStartupState::Enabled),
            (Some(false), false)
        );
        // EnabledByPolicy cannot be disabled by app: must be a no-op returning true
        assert_eq!(
            resolve_packaged_startup_transition(Some(false), PackagedStartupState::EnabledByPolicy),
            (None, true)
        );
    }

    #[test]
    fn win32_pfn_status_fails_closed_on_unexpected_errors() {
        assert!(!detect_packaged_status_from_win32(15700)); // APPMODEL_ERROR_NO_PACKAGE
        assert!(detect_packaged_status_from_win32(122)); // ERROR_INSUFFICIENT_BUFFER
        assert!(detect_packaged_status_from_win32(0)); // ERROR_SUCCESS
        assert!(detect_packaged_status_from_win32(5)); // unexpected error -> fail closed
    }

    #[test]
    fn windows_data_dir_isolates_packaged_store_and_fails_closed() {
        let legacy = resolve_windows_data_dir(
            false,
            Some("JustanITguy.WattPulse_abc123"),
            Some("C:\\Users\\Test\\AppData\\Local"),
            Some("C:\\Users\\Test\\AppData\\Roaming"),
        )
        .expect("non-packaged should resolve");
        assert_eq!(
            legacy,
            std::path::PathBuf::from("C:\\Users\\Test\\AppData\\Roaming")
                .join("wattpulse")
                .join("data")
        );

        let packaged = resolve_windows_data_dir(
            true,
            Some("JustanITguy.WattPulse_abc123"),
            Some("C:\\Users\\Test\\AppData\\Local"),
            Some("C:\\Users\\Test\\AppData\\Roaming"),
        )
        .expect("packaged should resolve isolated LocalState");
        assert_eq!(
            packaged,
            std::path::PathBuf::from("C:\\Users\\Test\\AppData\\Local")
                .join("Packages")
                .join("JustanITguy.WattPulse_abc123")
                .join("LocalState")
                .join("wattpulse")
                .join("data")
        );
        assert_ne!(packaged, legacy);

        // Fail closed when PFN or LOCALAPPDATA is missing: must NEVER fall back to %APPDATA%
        assert!(resolve_windows_data_dir(
            true,
            None,
            Some("C:\\Users\\Test\\AppData\\Local"),
            Some("C:\\Users\\Test\\AppData\\Roaming"),
        )
        .is_err());
        assert!(resolve_windows_data_dir(
            true,
            Some("   "),
            Some("C:\\Users\\Test\\AppData\\Local"),
            Some("C:\\Users\\Test\\AppData\\Roaming"),
        )
        .is_err());
        assert!(resolve_windows_data_dir(
            true,
            Some("JustanITguy.WattPulse_abc123"),
            None,
            Some("C:\\Users\\Test\\AppData\\Roaming"),
        )
        .is_err());
    }
}
