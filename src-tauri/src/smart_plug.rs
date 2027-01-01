use std::time::Duration;
use serde::Serialize;
use serde_json::Value;
use crate::types::{SmartPlugLiveStatus, SmartPlugSettings};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartPlugTestResult {
    pub ok: bool,
    pub watts: Option<f64>,
    pub voltage_v: Option<f64>,
    pub current_a: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub energy_counter_kind: Option<String>, // "lifetime" | "daily"
    pub month_energy_kwh: Option<f64>,
    pub provider_label: Option<String>,
    pub error: Option<String>,
}

fn extract_json_number_by_path(val: &Value, dot_path: &str) -> Option<f64> {
    let mut cur = val;
    for seg in dot_path.split('.').map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(idx) = seg.parse::<usize>() {
            cur = cur.get(idx)?;
        } else {
            cur = cur.get(seg)?;
        }
    }
    if let Some(n) = cur.as_f64() {
        return Some(n);
    }
    if let Some(s) = cur.as_str() {
        return s.trim().parse::<f64>().ok();
    }
    None
}

fn normalize_http_base(host: &str, port: Option<u16>) -> String {
    let trimmed = host.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.trim_end_matches('/').to_string()
    } else if let Some(p) = port {
        if p != 80 && p != 0 && !trimmed.contains(':') {
            format!("http://{trimmed}:{p}")
        } else {
            format!("http://{trimmed}")
        }
    } else {
        format!("http://{trimmed}")
    }
}

fn http_get_json(url: &str, bearer_or_pass: Option<&str>) -> Result<Value, String> {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(1800))
        .timeout_read(Duration::from_millis(2200))
        .timeout(Duration::from_millis(3200));
    if crate::msix::is_packaged_msix() {
        builder = builder.redirects(0);
    }
    let agent = builder.build();

    let mut req = agent.get(url);
    if let Some(tok) = bearer_or_pass {
        let t = tok.trim();
        if !t.is_empty() {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
    }

    let resp = req.call().map_err(|e| format!("HTTP lỗi: {e}"))?;
    resp.into_json::<Value>()
        .map_err(|e| format!("JSON không hợp lệ: {e}"))
}

const MAX_SANE_PLUG_WATTS: f64 = 5000.0;
const MAX_SANE_PLUG_KWH: f64 = 1_000_000.0;

fn sanitize_plug_watts(w: f64) -> Option<f64> {
    if w.is_finite() && (0.0..=MAX_SANE_PLUG_WATTS).contains(&w) {
        Some(w)
    } else {
        None
    }
}

fn sanitize_plug_kwh(kwh: f64) -> Option<f64> {
    if kwh.is_finite() && (0.0..=MAX_SANE_PLUG_KWH).contains(&kwh) {
        Some(kwh)
    } else {
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedPlugReading {
    pub watts: f64,
    pub voltage_v: Option<f64>,
    pub current_a: Option<f64>,
    pub energy_kwh: Option<f64>,
    pub energy_counter_kind: Option<String>,
    pub month_energy_kwh: Option<f64>,
}

pub fn parse_shelly_reading(v: &Value) -> Option<ParsedPlugReading> {
    // Shelly Gen2/Gen3 Switch.GetStatus or PM1.GetStatus:
    // { "apower": 152.4, "voltage": 229.1, "current": 0.72, "aenergy": { "total": 12450.5 } } (aenergy.total in Wh)
    if let Some(w) = extract_json_number_by_path(v, "apower").and_then(sanitize_plug_watts) {
        let volt = extract_json_number_by_path(v, "voltage");
        let curr = extract_json_number_by_path(v, "current");
        let energy_kwh = extract_json_number_by_path(v, "aenergy.total")
            .and_then(|wh| sanitize_plug_kwh(wh / 1000.0));
        return Some(ParsedPlugReading {
            watts: w,
            voltage_v: volt,
            current_a: curr,
            energy_kwh,
            energy_counter_kind: energy_kwh.map(|_| "lifetime".into()),
            month_energy_kwh: None,
        });
    }
    // Shelly Gen1 /meter/0: { "power": 152.4, "total": 60000 } (total in Watt-minutes -> / 60_000.0 = kWh)
    if let Some(w) = extract_json_number_by_path(v, "power").and_then(sanitize_plug_watts) {
        let volt = extract_json_number_by_path(v, "voltage");
        let curr = extract_json_number_by_path(v, "current");
        let energy_kwh = extract_json_number_by_path(v, "total")
            .and_then(|wmin| sanitize_plug_kwh(wmin / 60_000.0));
        return Some(ParsedPlugReading {
            watts: w,
            voltage_v: volt,
            current_a: curr,
            energy_kwh,
            energy_counter_kind: energy_kwh.map(|_| "lifetime".into()),
            month_energy_kwh: None,
        });
    }
    None
}

pub fn parse_shelly_json(v: &Value) -> Option<(f64, Option<f64>, Option<f64>)> {
    parse_shelly_reading(v).map(|r| (r.watts, r.voltage_v, r.current_a))
}

pub fn parse_tapo_reading(v: &Value) -> Option<ParsedPlugReading> {
    let today_kwh = extract_json_number_by_path(v, "today_energy")
        .or_else(|| extract_json_number_by_path(v, "result.today_energy"))
        .and_then(|wh| sanitize_plug_kwh(wh / 1000.0));
    let month_kwh = extract_json_number_by_path(v, "month_energy")
        .or_else(|| extract_json_number_by_path(v, "result.month_energy"))
        .and_then(|wh| sanitize_plug_kwh(wh / 1000.0));
    let lifetime_kwh = extract_json_number_by_path(v, "energy_kwh")
        .or_else(|| extract_json_number_by_path(v, "result.energy_kwh"))
        .and_then(sanitize_plug_kwh);

    let (energy_kwh, energy_counter_kind) = if let Some(lt) = lifetime_kwh {
        (Some(lt), Some("lifetime".into()))
    } else if let Some(td) = today_kwh {
        (Some(td), Some("daily".into()))
    } else {
        (None, None)
    };

    // Supports Tapo local bridge / API responses:
    // { "current_power": 154200 } (always mW -> W) or { "result": { "current_power": 154200 } } or { "power_w": 154.2 }
    if let Some(w) = extract_json_number_by_path(v, "power_w")
        .or_else(|| extract_json_number_by_path(v, "watts"))
        .or_else(|| extract_json_number_by_path(v, "power"))
        .and_then(sanitize_plug_watts)
    {
        return Some(ParsedPlugReading {
            watts: w,
            voltage_v: extract_json_number_by_path(v, "voltage"),
            current_a: extract_json_number_by_path(v, "current"),
            energy_kwh,
            energy_counter_kind,
            month_energy_kwh: month_kwh,
        });
    }
    if let Some(raw) = extract_json_number_by_path(v, "current_power")
        .or_else(|| extract_json_number_by_path(v, "result.current_power"))
    {
        // Tapo P110/P115 always reports current_power in milliwatts (e.g. 2400 mW = 2.4 W standby).
        let watts = sanitize_plug_watts(raw / 1000.0)?;
        return Some(ParsedPlugReading {
            watts,
            voltage_v: None,
            current_a: None,
            energy_kwh,
            energy_counter_kind,
            month_energy_kwh: month_kwh,
        });
    }
    None
}

pub fn parse_tapo_json(v: &Value) -> Option<(f64, Option<f64>, Option<f64>)> {
    parse_tapo_reading(v).map(|r| (r.watts, r.voltage_v, r.current_a))
}

fn is_lan_or_local_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost")
        || h.to_ascii_lowercase().ends_with(".local")
        || (!h.contains('.') && !h.contains(':'))
    {
        return !h.is_empty();
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_private() || v4.is_link_local()
            }
            std::net::IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                v6.is_loopback()
                    || (seg0 & 0xfe00) == 0xfc00 // ULA fc00::/7
                    || (seg0 & 0xffc0) == 0xfe80 // link-local fe80::/10
            }
        };
    }
    false
}

/// Validates Smart Plug host/URL for Microsoft Store builds:
/// rejects embedded userinfo (`user:pass@`), obvious query/fragment auth tokens,
/// and non-LAN hosts so unauthenticated local LAN polling stays safe.
pub fn validate_store_smart_plug_host(is_packaged: bool, host: &str) -> Result<(), String> {
    if !is_packaged {
        return Ok(());
    }
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let after_scheme = if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if trimmed.contains("://") {
        return Err("Bản Microsoft Store chỉ hỗ trợ http:// hoặc https:// cho ổ cắm LAN.".into());
    } else {
        trimmed
    };

    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if authority.contains('@') {
        return Err(
            "Bản Microsoft Store không cho phép nhúng tên đăng nhập/mật khẩu trong URL ổ cắm."
                .into(),
        );
    }

    let lower = after_scheme.to_ascii_lowercase();
    if let Some(q_idx) = lower.find(['?', '#']) {
        let query_frag = &lower[q_idx..];
        const TOKEN_KEYS: &[&str] = &[
            "token=",
            "auth=",
            "password=",
            "pass=",
            "passwd=",
            "secret=",
            "key=",
            "api_key=",
            "apikey=",
            "access_token=",
            "bearer=",
        ];
        if TOKEN_KEYS.iter().any(|k| query_frag.contains(k)) {
            return Err(
                "Bản Microsoft Store không cho phép nhúng mã xác thực/token trong URL ổ cắm."
                    .into(),
            );
        }
    }

    let host_only = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };

    if !is_lan_or_local_host(host_only) {
        return Err(
            "Bản Microsoft Store chỉ cho phép địa chỉ ổ cắm trong mạng LAN nội bộ (ví dụ 192.168.x.x, 10.x.x.x, localhost hoặc .local)."
                .into(),
        );
    }

    Ok(())
}

/// Store MSIX policy 10.5.4 guard: refuse sending non-empty username/password/bearer tokens
/// over plaintext HTTP or persisting unencrypted plug credentials in Store builds.
pub fn validate_store_smart_plug_config(
    is_packaged: bool,
    cfg: &SmartPlugSettings,
) -> Result<(), String> {
    if !is_packaged {
        return Ok(());
    }
    let has_user = !cfg.username.as_deref().unwrap_or("").trim().is_empty();
    let has_pass = !cfg.password.as_deref().unwrap_or("").trim().is_empty();
    if has_user || has_pass {
        return Err(
            "Bản Microsoft Store tạm tắt chế độ ổ cắm thông minh có mật khẩu/token qua HTTP. Hãy xóa mật khẩu/token để dùng ổ cắm LAN không xác thực."
                .into(),
        );
    }
    validate_store_smart_plug_host(true, &cfg.host)
}

/// Pre-persistence guard for `update_settings` IPC patches in Microsoft Store builds.
pub fn validate_store_smart_plug_patch(is_packaged: bool, patch: &Value) -> Result<(), String> {
    if !is_packaged {
        return Ok(());
    }
    let Some(sp) = patch.get("smartPlug").and_then(|v| v.as_object()) else {
        return Ok(());
    };
    if let Some(u) = sp.get("username").and_then(|v| v.as_str()) {
        if !u.trim().is_empty() {
            return Err(
                "Bản Microsoft Store không cho phép lưu tên đăng nhập ổ cắm thông minh."
                    .into(),
            );
        }
    }
    if let Some(p) = sp.get("password").and_then(|v| v.as_str()) {
        if !p.trim().is_empty() {
            return Err(
                "Bản Microsoft Store không cho phép lưu mật khẩu/token ổ cắm thông minh."
                    .into(),
            );
        }
    }
    if let Some(h) = sp.get("host").and_then(|v| v.as_str()) {
        validate_store_smart_plug_host(true, h)?;
    }
    Ok(())
}

pub fn poll_smart_plug(cfg: &SmartPlugSettings) -> SmartPlugTestResult {
    if let Err(msg) = validate_store_smart_plug_config(crate::msix::is_packaged_msix(), cfg) {
        return SmartPlugTestResult {
            ok: false,
            watts: None,
            voltage_v: None,
            current_a: None,
            energy_kwh: None,
            energy_counter_kind: None,
            month_energy_kwh: None,
            provider_label: None,
            error: Some(msg),
        };
    }

    let host = cfg.host.trim();
    if host.is_empty() {
        return SmartPlugTestResult {
            ok: false,
            watts: None,
            voltage_v: None,
            current_a: None,
            energy_kwh: None,
            energy_counter_kind: None,
            month_energy_kwh: None,
            provider_label: None,
            error: Some("Chưa nhập địa chỉ IP hoặc URL ổ cắm.".into()),
        };
    }

    match cfg.provider.as_str() {
        "shelly" => {
            let base = normalize_http_base(host, cfg.port);
            let candidates = [
                format!("{base}/rpc/Switch.GetStatus?id=0"),
                format!("{base}/rpc/PM1.GetStatus?id=0"),
                format!("{base}/meter/0"),
            ];
            let mut last_err = String::from("Không kết nối được tới Shelly trong mạng LAN.");
            for url in candidates {
                match http_get_json(&url, cfg.password.as_deref()) {
                    Ok(json) => {
                        if let Some(r) = parse_shelly_reading(&json) {
                            return SmartPlugTestResult {
                                ok: true,
                                watts: Some((r.watts * 10.0).round() / 10.0),
                                voltage_v: r.voltage_v,
                                current_a: r.current_a,
                                energy_kwh: r.energy_kwh,
                                energy_counter_kind: r.energy_counter_kind,
                                month_energy_kwh: r.month_energy_kwh,
                                provider_label: Some("Shelly LAN".into()),
                                error: None,
                            };
                        }
                    }
                    Err(e) => last_err = e,
                }
            }
            SmartPlugTestResult {
                ok: false,
                watts: None,
                voltage_v: None,
                current_a: None,
                energy_kwh: None,
                energy_counter_kind: None,
                month_energy_kwh: None,
                provider_label: Some("Shelly LAN".into()),
                error: Some(last_err),
            }
        }
        "tapo" => {
            let base = normalize_http_base(host, cfg.port);
            let url = if host.starts_with("http://") || host.starts_with("https://") {
                base
            } else {
                format!("{base}/energy")
            };
            match http_get_json(&url, cfg.password.as_deref()) {
                Ok(json) => {
                    if let Some(r) = parse_tapo_reading(&json) {
                        SmartPlugTestResult {
                            ok: true,
                            watts: Some((r.watts * 10.0).round() / 10.0),
                            voltage_v: r.voltage_v,
                            current_a: r.current_a,
                            energy_kwh: r.energy_kwh,
                            energy_counter_kind: r.energy_counter_kind,
                            month_energy_kwh: r.month_energy_kwh,
                            provider_label: Some("Tapo P110/P115".into()),
                            error: None,
                        }
                    } else {
                        SmartPlugTestResult {
                            ok: false,
                            watts: None,
                            voltage_v: None,
                            current_a: None,
                            energy_kwh: None,
                            energy_counter_kind: None,
                            month_energy_kwh: None,
                            provider_label: Some("Tapo P110/P115".into()),
                            error: Some("Phản hồi không chứa trường current_power / power_w.".into()),
                        }
                    }
                }
                Err(e) => SmartPlugTestResult {
                    ok: false,
                    watts: None,
                    voltage_v: None,
                    current_a: None,
                    energy_kwh: None,
                    energy_counter_kind: None,
                    month_energy_kwh: None,
                    provider_label: Some("Tapo P110/P115".into()),
                    error: Some(format!("Không kết nối được endpoint Tapo ({e}). Nếu dùng Home Assistant / Tapo Bridge, hãy nhập URL đầy đủ.")),
                },
            }
        }
        _ => {
            let url = normalize_http_base(host, cfg.port);
            let path = cfg
                .json_power_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("StatusSNS.ENERGY.Power");

            match http_get_json(&url, cfg.password.as_deref()) {
                Ok(json) => {
                    let watts = extract_json_number_by_path(&json, path)
                        .or_else(|| extract_json_number_by_path(&json, "apower"))
                        .or_else(|| extract_json_number_by_path(&json, "state"))
                        .or_else(|| extract_json_number_by_path(&json, "power"))
                        .or_else(|| extract_json_number_by_path(&json, "watts"))
                        .and_then(sanitize_plug_watts);

                    if let Some(w) = watts {
                        let volt = extract_json_number_by_path(&json, "StatusSNS.ENERGY.Voltage")
                            .or_else(|| extract_json_number_by_path(&json, "voltage"));
                        let curr = extract_json_number_by_path(&json, "StatusSNS.ENERGY.Current")
                            .or_else(|| extract_json_number_by_path(&json, "current"));
                        let custom_energy = cfg
                            .json_energy_path
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .and_then(|p| extract_json_number_by_path(&json, p))
                            .and_then(sanitize_plug_kwh);
                        let energy_kwh = custom_energy
                            .or_else(|| {
                                extract_json_number_by_path(&json, "StatusSNS.ENERGY.Total")
                                    .and_then(sanitize_plug_kwh)
                            })
                            .or_else(|| {
                                extract_json_number_by_path(&json, "aenergy.total")
                                    .and_then(|wh| sanitize_plug_kwh(wh / 1000.0))
                            })
                            .or_else(|| {
                                extract_json_number_by_path(&json, "energy_kwh")
                                    .and_then(sanitize_plug_kwh)
                            });
                        SmartPlugTestResult {
                            ok: true,
                            watts: Some((w.max(0.0) * 10.0).round() / 10.0),
                            voltage_v: volt,
                            current_a: curr,
                            energy_kwh,
                            energy_counter_kind: energy_kwh.map(|_| "lifetime".into()),
                            month_energy_kwh: None,
                            provider_label: Some("LAN HTTP Meter".into()),
                            error: None,
                        }
                    } else {
                        SmartPlugTestResult {
                            ok: false,
                            watts: None,
                            voltage_v: None,
                            current_a: None,
                            energy_kwh: None,
                            energy_counter_kind: None,
                            month_energy_kwh: None,
                            provider_label: Some("LAN HTTP Meter".into()),
                            error: Some(format!("Không tìm thấy giá trị số tại đường dẫn JSON '{path}'.")),
                        }
                    }
                }
                Err(e) => SmartPlugTestResult {
                    ok: false,
                    watts: None,
                    voltage_v: None,
                    current_a: None,
                    energy_kwh: None,
                    energy_counter_kind: None,
                    month_energy_kwh: None,
                    provider_label: Some("LAN HTTP Meter".into()),
                    error: Some(e),
                },
            }
        }
    }
}

pub fn to_live_status(cfg: &SmartPlugSettings, res: &SmartPlugTestResult, now_ms: i64) -> SmartPlugLiveStatus {
    SmartPlugLiveStatus {
        enabled: cfg.enabled,
        connected: res.ok,
        provider_label: res
            .provider_label
            .clone()
            .unwrap_or_else(|| cfg.provider.clone()),
        wall_watts: res.watts,
        voltage_v: res.voltage_v,
        current_a: res.current_a,
        residual_watts: None,
        energy_kwh: res.energy_kwh,
        energy_counter_kind: res.energy_counter_kind.clone(),
        month_energy_kwh: res.month_energy_kwh,
        last_updated_ts: if res.ok { Some(now_ms) } else { None },
        error: res.error.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_shelly_gen2_tasmota_and_tapo_payloads() {
        let shelly = json!({
            "id": 0,
            "apower": 148.6,
            "voltage": 227.4,
            "current": 0.68,
            "aenergy": { "total": 12450.5 }
        });
        let r_shelly = parse_shelly_reading(&shelly).unwrap();
        assert!((r_shelly.watts - 148.6).abs() < 0.01);
        assert!((r_shelly.voltage_v.unwrap() - 227.4).abs() < 0.01);
        assert!((r_shelly.current_a.unwrap() - 0.68).abs() < 0.01);
        assert!((r_shelly.energy_kwh.unwrap() - 12.4505).abs() < 1e-6);
        assert_eq!(r_shelly.energy_counter_kind.as_deref(), Some("lifetime"));

        let shelly_g1 = json!({ "power": 92.0, "total": 30000.0 });
        let r_g1 = parse_shelly_reading(&shelly_g1).unwrap();
        assert!((r_g1.energy_kwh.unwrap() - 0.5).abs() < 1e-6);

        let tapo = json!({
            "result": {
                "current_power": 162400,
                "today_energy": 1450,
                "month_energy": 42800
            }
        });
        let r_tapo = parse_tapo_reading(&tapo).unwrap();
        assert!((r_tapo.watts - 162.4).abs() < 0.01);
        assert!((r_tapo.energy_kwh.unwrap() - 1.45).abs() < 1e-6);
        assert!((r_tapo.month_energy_kwh.unwrap() - 42.8).abs() < 1e-6);
        assert_eq!(r_tapo.energy_counter_kind.as_deref(), Some("daily"));

        // Standby draw under 3.5 W (2400 mW) must still convert from mW -> 2.4 W, not 2400 W!
        let tapo_standby = json!({ "result": { "current_power": 2400 } });
        let (tsw, _, _) = parse_tapo_json(&tapo_standby).unwrap();
        assert!((tsw - 2.4).abs() < 0.01);

        // Insane telemetry glitches (> 5000 W) must be rejected
        let bad_shelly = json!({ "apower": 99999.0 });
        assert!(parse_shelly_json(&bad_shelly).is_none());

        let tasmota = json!({ "StatusSNS": { "ENERGY": { "Power": 171.5, "Voltage": 230.0 } } });
        let w_tas = extract_json_number_by_path(&tasmota, "StatusSNS.ENERGY.Power").unwrap();
        assert!((w_tas - 171.5).abs() < 0.01);

        let ha = json!({ "entity_id": "sensor.pc_power", "state": "139.2" });
        let w_ha = extract_json_number_by_path(&ha, "state").unwrap();
        assert!((w_ha - 139.2).abs() < 0.01);
    }

    #[test]
    fn store_build_blocks_authenticated_smart_plug_and_allows_unauthenticated_lan() {
        let mut cfg = SmartPlugSettings {
            enabled: true,
            provider: "shelly".into(),
            host: "192.168.1.50".into(),
            port: Some(80),
            ..SmartPlugSettings::default()
        };
        assert!(validate_store_smart_plug_config(true, &cfg).is_ok());

        cfg.password = Some("ha_secret_token".into());
        assert!(validate_store_smart_plug_config(true, &cfg).is_err());
        assert!(validate_store_smart_plug_config(false, &cfg).is_ok());

        cfg.password = None;
        cfg.username = Some("admin".into());
        assert!(validate_store_smart_plug_config(true, &cfg).is_err());

        // URL userinfo, query tokens, and public hosts must be rejected in Store builds
        cfg.username = None;
        cfg.host = "http://user:pass@192.168.1.50".into();
        assert!(validate_store_smart_plug_config(true, &cfg).is_err());

        cfg.host = "http://192.168.1.50/rpc?token=secret123".into();
        assert!(validate_store_smart_plug_config(true, &cfg).is_err());

        cfg.host = "https://plug.example.com".into();
        assert!(validate_store_smart_plug_config(true, &cfg).is_err());

        cfg.host = "shelly-desk.local".into();
        assert!(validate_store_smart_plug_config(true, &cfg).is_ok());

        // Pre-persistence IPC patch guard must reject non-empty credentials & unsafe URLs,
        // while allowing clearing credentials (empty strings) and LAN hosts
        let bad_patch = json!({ "smartPlug": { "password": "secret" } });
        assert!(validate_store_smart_plug_patch(true, &bad_patch).is_err());
        assert!(validate_store_smart_plug_patch(false, &bad_patch).is_ok());

        let bad_host_patch = json!({ "smartPlug": { "host": "http://192.168.1.50/?api_key=abc" } });
        assert!(validate_store_smart_plug_patch(true, &bad_host_patch).is_err());

        let clear_patch = json!({ "smartPlug": { "username": "", "password": "", "host": "192.168.1.50" } });
        assert!(validate_store_smart_plug_patch(true, &clear_patch).is_ok());
    }
}
