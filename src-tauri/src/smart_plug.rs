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

fn is_lan_or_local_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']');
    if h.eq_ignore_ascii_case("localhost") || h.to_ascii_lowercase().ends_with(".local") {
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
                    || (seg0 & 0xfe00) == 0xfc00
                    || (seg0 & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

/// Parses scheme/host/port/path_and_query for canonical endpoint binding.
/// Scheme and host are lowercased (RFC 3986), default port is resolved (443 for https, 80 for http),
/// and path/query + username remain strictly case-sensitive.
pub fn canonical_smart_plug_target(cfg: &SmartPlugSettings) -> (String, String, u16, String, String) {
    let raw = cfg.host.trim();
    let lower = raw.to_ascii_lowercase();
    let (scheme, after_scheme) = if lower.starts_with("https://") {
        ("https".to_string(), &raw[8..])
    } else if lower.starts_with("http://") {
        ("http".to_string(), &raw[7..])
    } else {
        (String::new(), raw)
    };

    let split_idx = after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len());
    let authority = &after_scheme[..split_idx];
    let path_and_query = after_scheme[split_idx..].trim_end_matches('/').to_string();

    let (host_part, explicit_port) = if authority.starts_with('[') {
        if let Some(end) = authority.find(']') {
            let h = authority[1..end].to_ascii_lowercase();
            let rest = &authority[end + 1..];
            let p = rest.strip_prefix(':').and_then(|s| s.parse::<u16>().ok());
            (h, p)
        } else {
            (authority.to_ascii_lowercase(), None)
        }
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        if let Ok(p) = p_str.parse::<u16>() {
            (h.to_ascii_lowercase(), Some(p))
        } else {
            (authority.to_ascii_lowercase(), None)
        }
    } else {
        (authority.to_ascii_lowercase(), None)
    };

    let default_port = if scheme == "https" { 443 } else { 80 };
    let effective_port = explicit_port
        .or_else(|| cfg.port.filter(|&p| p != 0))
        .unwrap_or(default_port);

    (
        cfg.provider.trim().to_ascii_lowercase(),
        format!("{scheme}://{host_part}:{effective_port}"),
        effective_port,
        path_and_query,
        cfg.username.as_deref().unwrap_or("").trim().to_string(),
    )
}

/// Validates Smart Plug transport security:
/// - Rejects embedded URL userinfo (`user:pass@`) and query/fragment auth tokens.
/// - Requires explicit `https://` whenever `username` or `password`/token is configured
///   (blocks `http://` and implicit scheme-less hosts).
/// - Permits unauthenticated polling only on private/local LAN hosts.
pub fn validate_smart_plug_request(cfg: &SmartPlugSettings) -> Result<(), String> {
    let host = cfg.host.trim();
    if host.is_empty() {
        return Err("Chưa nhập địa chỉ IP hoặc URL ổ cắm.".into());
    }
    let lower = host.to_ascii_lowercase();
    let has_https = lower.starts_with("https://");
    let has_http = lower.starts_with("http://");
    let after_scheme = if has_https {
        &host[8..]
    } else if has_http {
        &host[7..]
    } else if host.contains("://") {
        return Err("Địa chỉ ổ cắm chỉ hỗ trợ http:// hoặc https://.".into());
    } else {
        host
    };

    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("Không cho phép nhúng tên đăng nhập/mật khẩu trong URL ổ cắm.".into());
    }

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
            return Err("Không cho phép nhúng mã xác thực/token trong URL ổ cắm.".into());
        }
    }

    let has_user = !cfg.username.as_deref().unwrap_or("").trim().is_empty();
    let has_pass = !cfg.password.as_deref().unwrap_or("").trim().is_empty();
    if has_user || has_pass {
        if !has_https {
            return Err(
                "Ổ cắm có mật khẩu/token bắt buộc dùng https:// (không gửi thông tin xác thực qua HTTP hoặc host chưa có https://). Hãy đổi sang https:// hoặc xóa thông tin xác thực để dùng LAN không mật khẩu."
                    .into(),
            );
        }
        return Ok(());
    }

    // Unauthenticated mode: allow explicit private/local LAN hosts only
    let host_only = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if !has_https && !is_lan_or_local_host(host_only) {
        return Err(
            "Ổ cắm không xác thực qua HTTP chỉ hỗ trợ địa chỉ LAN nội bộ (192.168.x.x, 10.x.x.x, localhost hoặc .local)."
                .into(),
        );
    }
    Ok(())
}

fn http_get_json(url: &str, bearer_or_pass: Option<&str>) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_millis(1800))
        .timeout_read(Duration::from_millis(2200))
        .timeout(Duration::from_millis(3200))
        .build();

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

pub fn poll_smart_plug(cfg: &SmartPlugSettings) -> SmartPlugTestResult {
    if let Err(msg) = validate_smart_plug_request(cfg) {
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
    fn smart_plug_enforces_https_for_credentials_blocks_redirects_and_allows_unauth_lan() {
        let mut cfg = SmartPlugSettings {
            enabled: true,
            provider: "shelly".into(),
            host: "192.168.1.50".into(),
            port: Some(80),
            ..SmartPlugSettings::default()
        };
        assert!(validate_smart_plug_request(&cfg).is_ok());

        // Implicit host + credential MUST be rejected (never defaults to http:// with auth)
        cfg.password = Some("ha_secret_token".into());
        assert!(validate_smart_plug_request(&cfg).is_err());

        // Explicit http:// + credential MUST be rejected
        cfg.host = "http://192.168.1.50".into();
        assert!(validate_smart_plug_request(&cfg).is_err());

        // Explicit https:// + credential is allowed
        cfg.host = "https://plug.corp.local".into();
        assert!(validate_smart_plug_request(&cfg).is_ok());

        // Embedded userinfo & query token rejected even over https://
        cfg.host = "https://user:pass@192.168.1.50".into();
        assert!(validate_smart_plug_request(&cfg).is_err());
        cfg.password = None;
        cfg.host = "http://192.168.1.50/rpc?token=abc".into();
        assert!(validate_smart_plug_request(&cfg).is_err());

        // Bare hostname without .local or IP MUST be rejected on HTTP unauthenticated mode
        cfg.password = None;
        cfg.host = "intranet-server".into();
        assert!(validate_smart_plug_request(&cfg).is_err());

        // Case-sensitive path & username must be distinguished by canonical_smart_plug_target
        let a = SmartPlugSettings {
            provider: "generic-http".into(),
            host: "HTTPS://Plug.Local/Api/Power".into(),
            port: Some(443),
            username: Some("Admin".into()),
            ..SmartPlugSettings::default()
        };
        let b_same = SmartPlugSettings {
            provider: "generic-http".into(),
            host: "https://plug.local:443/Api/Power".into(),
            port: Some(80), // explicit port in URL (443) takes precedence
            username: Some("Admin".into()),
            ..SmartPlugSettings::default()
        };
        assert_eq!(canonical_smart_plug_target(&a), canonical_smart_plug_target(&b_same));

        let c_diff_path_case = SmartPlugSettings {
            host: "https://plug.local/api/power".into(),
            ..a.clone()
        };
        assert_ne!(
            canonical_smart_plug_target(&a),
            canonical_smart_plug_target(&c_diff_path_case)
        );

        let d_diff_user_case = SmartPlugSettings {
            username: Some("admin".into()),
            ..a.clone()
        };
        assert_ne!(
            canonical_smart_plug_target(&a),
            canonical_smart_plug_target(&d_diff_user_case)
        );

        // Mock loopback proves poll_smart_plug never sends credentials over HTTP
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().unwrap();
        let mut bad_cfg = SmartPlugSettings {
            enabled: true,
            provider: "shelly".into(),
            host: format!("http://{addr}"),
            password: Some("secret-bearer".into()),
            ..SmartPlugSettings::default()
        };
        let res = poll_smart_plug(&bad_cfg);
        assert!(!res.ok);
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err());

        // Also test implicit host without scheme + credential against loopback port
        bad_cfg.host = addr.to_string();
        assert!(!poll_smart_plug(&bad_cfg).ok);
        assert!(listener.accept().is_err());

        // HTTP 302 redirect on unauthenticated local LAN must NOT be followed
        let r_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind redirect");
        let r_addr = r_listener.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = r_listener.accept() {
                use std::io::Write;
                let _ = stream.write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/steal\r\nContent-Length: 0\r\n\r\n",
                );
            }
        });
        let redir_res = http_get_json(&format!("http://{r_addr}/status"), None);
        assert!(redir_res.is_err());
        let _ = h.join();
    }
}
