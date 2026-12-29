use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::types::{AppSettings, EnterprisePolicy, LiveSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrollRequest {
    pub server_url: String,
    pub enrollment_key: String,
    pub display_name: String,
    #[serde(default)]
    pub department: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrollServerResponse {
    pub device_id: String,
    pub device_token: String,
    pub org_id: String,
    pub org_name: String,
    pub department: String,
    pub policy: EnterprisePolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnenrollRequest {
    #[serde(default)]
    pub unenroll_otp: String,
    #[serde(default)]
    pub admin_email: String,
    #[serde(default)]
    pub admin_password: String,
    #[serde(default)]
    pub totp_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnterpriseActionResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<AppSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires_totp: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatPayload {
    pub ts: i64,
    pub wall_watts: f64,
    pub cpu_watts: f64,
    pub gpu_watts: f64,
    pub today_kwh: f64,
    pub month_kwh: f64,
    pub active_sec: f64,
    pub power_mode: String,
    pub on_battery: bool,
    pub battery_pct: Option<i32>,
    pub os_platform: String,
    pub form_factor: String,
    pub app_version: String,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartbeatServerResponse {
    pub ok: bool,
    pub status: Option<String>,
    pub policy: Option<EnterprisePolicy>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServerErrorBody {
    error: Option<String>,
    message: Option<String>,
    requires_totp: Option<bool>,
}

pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Vui lòng nhập địa chỉ Enterprise Server.".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") {
        return Err(
            "Kết nối Enterprise bắt buộc sử dụng https:// để bảo vệ token và thông tin xác thực."
                .into(),
        );
    }
    let Some(rest) = lower.strip_prefix("https://") else {
        return Err("Địa chỉ Enterprise Server phải bắt đầu bằng https://.".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || trimmed.len() < 11 {
        return Err("Địa chỉ Enterprise Server không hợp lệ.".into());
    }
    Ok(trimmed.to_string())
}

pub fn detect_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Workstation".into())
}

pub fn detect_os_platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

pub fn detect_form_factor(snap: Option<&LiveSnapshot>) -> &'static str {
    if let Some(s) = snap {
        if let Some(ref b) = s.battery {
            if b.present {
                return "laptop";
            }
        }
    }
    "desktop"
}

pub fn build_heartbeat_payload(snap: &LiveSnapshot, settings: &AppSettings) -> HeartbeatPayload {
    let power_mode = snap
        .automation
        .as_ref()
        .map(|a| a.effective_mode.clone())
        .unwrap_or_else(|| settings.power_automation.active_mode.clone());
    let (on_battery, battery_pct) = snap
        .battery
        .as_ref()
        .filter(|b| b.present)
        .map(|b| (!b.ac_online, b.percent))
        .unwrap_or((false, None));

    HeartbeatPayload {
        ts: snap.ts,
        wall_watts: (snap.wall_watts * 10.0).round() / 10.0,
        cpu_watts: (snap.cpu_watts * 10.0).round() / 10.0,
        gpu_watts: (snap.gpu_watts * 10.0).round() / 10.0,
        today_kwh: (snap.today_kwh * 10000.0).round() / 10000.0,
        month_kwh: (snap.month_kwh * 10000.0).round() / 10000.0,
        active_sec: snap.today_active_sec.round(),
        power_mode,
        on_battery,
        battery_pct,
        os_platform: detect_os_platform().to_string(),
        form_factor: detect_form_factor(Some(snap)).to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// Apply authoritative organization policy onto local employee settings.
pub fn apply_policy_to_settings(settings: &mut AppSettings, policy: &EnterprisePolicy) {
    settings.enterprise.policy = policy.clone();
    if settings.enterprise.app_mode == "enterprise_employee" && policy.lock_employee_settings {
        settings.tariff_mode = policy.tariff_mode.clone();
        settings.fixed_rate_vnd = policy.fixed_rate_vnd.clamp(500.0, 20000.0);
        settings.vat_percent = policy.vat_percent.clamp(0.0, 30.0);
    }
}

fn parse_ureq_error(err: ureq::Error) -> (String, bool) {
    match err {
        ureq::Error::Status(code, resp) => {
            if let Ok(body) = resp.into_json::<ServerErrorBody>() {
                let msg = body
                    .message
                    .or(body.error)
                    .unwrap_or_else(|| format!("Máy chủ trả về lỗi HTTP {code}."));
                return (msg, body.requires_totp.unwrap_or(false));
            }
            (format!("Máy chủ trả về lỗi HTTP {code}."), false)
        }
        ureq::Error::Transport(t) => (
            format!("Không kết nối được tới Enterprise Server ({t})."),
            false,
        ),
    }
}

pub fn enroll_with_server(
    req: &EnrollRequest,
    snap: Option<&LiveSnapshot>,
) -> Result<(String, EnrollServerResponse), String> {
    let base = normalize_server_url(&req.server_url)?;
    let key = req.enrollment_key.trim();
    if key.is_empty() {
        return Err("Vui lòng nhập Mã kích hoạt công ty (Enrollment Key).".into());
    }

    let hostname = detect_hostname();
    let display_name = if req.display_name.trim().is_empty() {
        hostname.clone()
    } else {
        req.display_name.trim().to_string()
    };

    let body = serde_json::json!({
        "enrollmentKey": key,
        "displayName": display_name,
        "hostname": hostname,
        "department": req.department.trim(),
        "osPlatform": detect_os_platform(),
        "formFactor": detect_form_factor(snap),
        "appVersion": env!("CARGO_PKG_VERSION"),
    });

    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();

    let resp = agent
        .post(&format!("{base}/api/enroll"))
        .set("Content-Type", "application/json")
        .send_json(body)
        .map_err(|e| parse_ureq_error(e).0)?;

    let parsed: EnrollServerResponse = resp
        .into_json()
        .map_err(|e| format!("Phản hồi đăng ký từ máy chủ không hợp lệ: {e}"))?;

    Ok((base, parsed))
}

pub fn send_heartbeat(
    server_url: &str,
    device_token: &str,
    payload: &HeartbeatPayload,
) -> Result<HeartbeatServerResponse, String> {
    let base = normalize_server_url(server_url)?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .build();

    let resp = agent
        .post(&format!("{base}/api/telemetry/heartbeat"))
        .set("Content-Type", "application/json")
        .set("Authorization", &format!("Bearer {device_token}"))
        .send_json(serde_json::to_value(payload).map_err(|e| e.to_string())?)
        .map_err(|e| parse_ureq_error(e).0)?;

    resp.into_json::<HeartbeatServerResponse>()
        .map_err(|e| format!("Phản hồi heartbeat không hợp lệ: {e}"))
}

pub fn unenroll_with_server(
    server_url: &str,
    device_token: &str,
    req: &UnenrollRequest,
) -> Result<(), (String, bool)> {
    let base = normalize_server_url(server_url).map_err(|e| (e, false))?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();

    let body = serde_json::json!({
        "unenrollOtp": req.unenroll_otp.trim(),
        "adminEmail": req.admin_email.trim(),
        "adminPassword": req.admin_password,
        "totpCode": req.totp_code.trim(),
    });

    agent
        .post(&format!("{base}/api/device/unenroll"))
        .set("Content-Type", "application/json")
        .set("Authorization", &format!("Bearer {device_token}"))
        .send_json(body)
        .map_err(parse_ureq_error)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::BatteryTelemetry;

    #[test]
    fn normalize_server_url_requires_https_and_rejects_http_or_userinfo() {
        assert_eq!(
            normalize_server_url("  https://energy.corp.local:4780/// ").unwrap(),
            "https://energy.corp.local:4780"
        );
        assert!(normalize_server_url("http://192.168.1.50:4780").is_err());
        assert!(normalize_server_url("https://user:pass@energy.corp.local").is_err());
        assert!(normalize_server_url("ftp://bad.host").is_err());
        assert!(normalize_server_url("").is_err());
    }

    #[test]
    fn enterprise_calls_fail_closed_before_sending_to_legacy_http_loopback() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}");

        let enroll_res = enroll_with_server(
            &EnrollRequest {
                server_url: url.clone(),
                enrollment_key: "KEY-123".into(),
                display_name: "PC-1".into(),
                department: "Eng".into(),
            },
            None,
        );
        assert!(enroll_res.is_err());

        let hb_res = send_heartbeat(
            &url,
            "wp_dev_secret",
            &HeartbeatPayload {
                ts: 1,
                wall_watts: 50.0,
                cpu_watts: 20.0,
                gpu_watts: 10.0,
                today_kwh: 0.1,
                month_kwh: 1.0,
                active_sec: 10.0,
                power_mode: "balanced".into(),
                on_battery: false,
                battery_pct: None,
                os_platform: "windows".into(),
                form_factor: "desktop".into(),
                app_version: "2.2.0".into(),
            },
        );
        assert!(hb_res.is_err());

        let unenroll_res = unenroll_with_server(
            &url,
            "wp_dev_secret",
            &UnenrollRequest {
                unenroll_otp: "123456".into(),
                admin_email: "".into(),
                admin_password: "".into(),
                totp_code: "".into(),
            },
        );
        assert!(unenroll_res.is_err());

        // Listener must never receive a single connection attempt
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err());
    }

    #[test]
    fn apply_policy_locks_tariff_for_enrolled_employee_but_not_personal_mode() {
        let mut settings = AppSettings::default();
        settings.tariff_mode = "evn-5-tier".into();
        settings.fixed_rate_vnd = 3500.0;
        settings.vat_percent = 8.0;
        settings.enterprise.app_mode = "enterprise_employee".into();

        let policy = EnterprisePolicy {
            tariff_mode: "fixed".into(),
            fixed_rate_vnd: 4200.0,
            vat_percent: 10.0,
            telemetry_interval_sec: 45,
            privacy_tier: "tier1_energy_only".into(),
            lock_employee_settings: true,
            require_admin_to_unenroll: true,
            offline_alert_minutes: 15,
            updated_at: 1000,
        };
        apply_policy_to_settings(&mut settings, &policy);
        assert_eq!(settings.tariff_mode, "fixed");
        assert_eq!(settings.fixed_rate_vnd, 4200.0);
        assert_eq!(settings.vat_percent, 10.0);

        // Personal mode should NOT have its tariff overwritten
        let mut personal = AppSettings::default();
        personal.enterprise.app_mode = "personal".into();
        apply_policy_to_settings(&mut personal, &policy);
        assert_eq!(personal.tariff_mode, "evn-5-tier");
        assert_eq!(personal.fixed_rate_vnd, 3500.0);
    }

    #[test]
    fn heartbeat_payload_detects_laptop_battery_and_omits_app_titles() {
        let mut snap = LiveSnapshot::default();
        snap.ts = 1_750_000_000_000;
        snap.wall_watts = 42.36;
        snap.today_kwh = 0.85432;
        snap.month_kwh = 14.22119;
        snap.foreground_title = "Confidential HR Sheet.xlsx".into();
        snap.battery = Some(BatteryTelemetry {
            present: true,
            ac_online: false,
            charging: false,
            percent: Some(74),
            discharge_watts: Some(18.5),
            charge_watts: None,
            system_input_watts: None,
            remaining_wh: None,
        });

        let payload = build_heartbeat_payload(&snap, &AppSettings::default());
        let json = serde_json::to_string(&payload).unwrap();
        assert_eq!(payload.form_factor, "laptop");
        assert!(payload.on_battery);
        assert_eq!(payload.battery_pct, Some(74));
        assert!(!json.contains("Confidential HR Sheet"));
    }
}
