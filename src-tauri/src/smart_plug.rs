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
    let agent = ureq::AgentBuilder::new()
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

pub fn parse_shelly_json(v: &Value) -> Option<(f64, Option<f64>, Option<f64>)> {
    // Shelly Gen2/Gen3 Switch.GetStatus or PM1.GetStatus: { "apower": 152.4, "voltage": 229.1, "current": 0.72 }
    if let Some(w) = extract_json_number_by_path(v, "apower") {
        let volt = extract_json_number_by_path(v, "voltage");
        let curr = extract_json_number_by_path(v, "current");
        return Some((w.max(0.0), volt, curr));
    }
    // Shelly Gen1 /meter/0: { "power": 152.4 }
    if let Some(w) = extract_json_number_by_path(v, "power") {
        let volt = extract_json_number_by_path(v, "voltage");
        let curr = extract_json_number_by_path(v, "current");
        return Some((w.max(0.0), volt, curr));
    }
    None
}

pub fn parse_tapo_json(v: &Value) -> Option<(f64, Option<f64>, Option<f64>)> {
    // Supports Tapo local bridge / API responses:
    // { "current_power": 154200 } (mW -> W) or { "result": { "current_power": 154200 } } or { "power_w": 154.2 }
    if let Some(w) = extract_json_number_by_path(v, "power_w")
        .or_else(|| extract_json_number_by_path(v, "watts"))
        .or_else(|| extract_json_number_by_path(v, "power"))
    {
        return Some((w.max(0.0), extract_json_number_by_path(v, "voltage"), extract_json_number_by_path(v, "current")));
    }
    if let Some(raw) = extract_json_number_by_path(v, "current_power")
        .or_else(|| extract_json_number_by_path(v, "result.current_power"))
    {
        // Tapo P110/P115 reports current_power in milliwatts when > 3500
        let watts = if raw > 3500.0 { raw / 1000.0 } else { raw };
        return Some((watts.max(0.0), None, None));
    }
    None
}

pub fn poll_smart_plug(cfg: &SmartPlugSettings) -> SmartPlugTestResult {
    let host = cfg.host.trim();
    if host.is_empty() {
        return SmartPlugTestResult {
            ok: false,
            watts: None,
            voltage_v: None,
            current_a: None,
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
                        if let Some((w, v, a)) = parse_shelly_json(&json) {
                            return SmartPlugTestResult {
                                ok: true,
                                watts: Some((w * 10.0).round() / 10.0),
                                voltage_v: v,
                                current_a: a,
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
                    if let Some((w, v, a)) = parse_tapo_json(&json) {
                        SmartPlugTestResult {
                            ok: true,
                            watts: Some((w * 10.0).round() / 10.0),
                            voltage_v: v,
                            current_a: a,
                            provider_label: Some("Tapo P110/P115".into()),
                            error: None,
                        }
                    } else {
                        SmartPlugTestResult {
                            ok: false,
                            watts: None,
                            voltage_v: None,
                            current_a: None,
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
                        .or_else(|| extract_json_number_by_path(&json, "watts"));

                    if let Some(w) = watts {
                        let volt = extract_json_number_by_path(&json, "StatusSNS.ENERGY.Voltage")
                            .or_else(|| extract_json_number_by_path(&json, "voltage"));
                        let curr = extract_json_number_by_path(&json, "StatusSNS.ENERGY.Current")
                            .or_else(|| extract_json_number_by_path(&json, "current"));
                        SmartPlugTestResult {
                            ok: true,
                            watts: Some((w.max(0.0) * 10.0).round() / 10.0),
                            voltage_v: volt,
                            current_a: curr,
                            provider_label: Some("LAN HTTP Meter".into()),
                            error: None,
                        }
                    } else {
                        SmartPlugTestResult {
                            ok: false,
                            watts: None,
                            voltage_v: None,
                            current_a: None,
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
        let shelly = json!({ "id": 0, "apower": 148.6, "voltage": 227.4, "current": 0.68 });
        let (w, v, a) = parse_shelly_json(&shelly).unwrap();
        assert!((w - 148.6).abs() < 0.01);
        assert!((v.unwrap() - 227.4).abs() < 0.01);
        assert!((a.unwrap() - 0.68).abs() < 0.01);

        let tapo = json!({ "result": { "current_power": 162400 } });
        let (tw, _, _) = parse_tapo_json(&tapo).unwrap();
        assert!((tw - 162.4).abs() < 0.01);

        let tasmota = json!({ "StatusSNS": { "ENERGY": { "Power": 171.5, "Voltage": 230.0 } } });
        let w_tas = extract_json_number_by_path(&tasmota, "StatusSNS.ENERGY.Power").unwrap();
        assert!((w_tas - 171.5).abs() < 0.01);

        let ha = json!({ "entity_id": "sensor.pc_power", "state": "139.2" });
        let w_ha = extract_json_number_by_path(&ha, "state").unwrap();
        assert!((w_ha - 139.2).abs() < 0.01);
    }
}
