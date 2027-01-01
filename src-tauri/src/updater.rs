use serde::Serialize;
use tauri::{AppHandle, WebviewWindow};

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Channel {
    Store,
    Github,
    Manual,
}

fn channel(app: &AppHandle) -> Channel {
    if crate::msix::is_packaged_msix() {
        return packaged_channel(crate::msix::current_package_family_name().as_deref());
    }
    if signed::configured(app) && signed::install_path().is_some() {
        return Channel::Github;
    }
    Channel::Manual
}

fn packaged_channel(family: Option<&str>) -> Channel {
    if family.is_some_and(|name| name.starts_with("JustanITguy.WattPulse_")) {
        Channel::Store
    } else {
        Channel::Manual
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    channel: Channel,
    current_version: String,
    phase: &'static str,
    version: Option<String>,
    notes: Option<String>,
    downloaded: u64,
    total: Option<u64>,
    postponed: bool,
    error: Option<&'static str>,
}

fn require_dashboard(window: &WebviewWindow) -> Result<(), &'static str> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Chỉ có thể cập nhật từ bảng điều khiển.")
    }
}

#[tauri::command]
pub fn updater_status(app: AppHandle, window: WebviewWindow) -> Result<Status, &'static str> {
    require_dashboard(&window)?;
    Ok(status(&app))
}

fn status(app: &AppHandle) -> Status {
    let mut status = Status {
        channel: channel(app),
        current_version: app.package_info().version.to_string(),
        phase: "idle",
        version: None,
        notes: None,
        downloaded: 0,
        total: None,
        postponed: false,
        error: None,
    };
    if status.channel == Channel::Github {
        signed::snapshot(app, &mut status);
    }
    status
}

#[tauri::command]
pub async fn updater_action(
    app: AppHandle,
    window: WebviewWindow,
    action: String,
) -> Result<Status, &'static str> {
    require_dashboard(&window)?;
    match (channel(&app), action.as_str()) {
        #[cfg(windows)]
        (Channel::Store, "store") => {
            use windows::core::w;
            use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
            let result = unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    w!("ms-windows-store://downloadsandupdates"),
                    None,
                    None,
                    SW_SHOWNORMAL,
                )
            };
            if result.0 as isize <= 32 {
                return Err("Không mở được Microsoft Store. Hãy mở mục Tải xuống trong Store.");
            }
        }
        (Channel::Github, "check" | "download" | "restart" | "later") => {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || signed::act(&handle, &action))
                .await
                .map_err(|_| "Không thể xử lý cập nhật.")??;
        }
        _ => return Err("Kênh cài đặt này không hỗ trợ thao tác cập nhật."),
    }
    Ok(status(&app))
}

pub fn setup(app: &AppHandle) {
    signed::setup(app);
}

#[cfg(all(
    feature = "github-updater",
    target_arch = "x86_64",
    any(windows, target_os = "linux")
))]
#[path = "updater_signed.rs"]
mod signed;

#[cfg(not(all(
    feature = "github-updater",
    target_arch = "x86_64",
    any(windows, target_os = "linux")
)))]
mod signed {
    use super::{AppHandle, Status};
    pub fn configured(_: &AppHandle) -> bool {
        false
    }
    pub fn install_path() -> Option<std::path::PathBuf> {
        None
    }
    pub fn setup(_: &AppHandle) {}
    pub fn snapshot(_: &AppHandle, _: &mut Status) {}
    pub fn act(_: &AppHandle, _: &str) -> Result<(), &'static str> {
        Err("Kênh cài đặt này không hỗ trợ thao tác cập nhật.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_packaged_and_unknown_identities_cannot_select_github() {
        assert!(packaged_channel(Some("JustanITguy.WattPulse_test")) == Channel::Store);
        assert!(packaged_channel(Some("Other.WattPulse_test")) == Channel::Manual);
        assert!(packaged_channel(None) == Channel::Manual);
    }

    #[test]
    fn updater_existing_settings_default_to_no_automatic_requests() {
        let settings: crate::types::AppSettings = serde_json::from_str("{}").unwrap();
        assert!(!settings.automatic_update_checks);
    }
}
