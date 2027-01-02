use super::{channel, Channel, Status};
use crate::{
    app_catalog::is_render_creative_key, idle_policy::is_explicit_headless_render_or_ai_key,
    types::RawSensorTick, AppCore, SharedState,
};
use semver::Version;
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::sync::{atomic::Ordering, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Update, UpdaterExt};

const REPO: &str = "https://github.com/Kazuken123/WattPulse";
const TARGET: &str = if cfg!(windows) {
    "windows-x86_64-nsis"
} else {
    "linux-x86_64-appimage"
};
const META_LIMIT: usize = 64 * 1024;
const ARTIFACT_LIMIT: usize = 256 * 1024 * 1024;
const BUSY: &str = "Máy đang bận. Hãy thử lại khi tác vụ đang chạy kết thúc.";
const OFFLINE: &str = "Không thể kết nối GitHub. Kiểm tra mạng rồi thử lại.";
const INVALID: &str = "Thông tin hoặc chữ ký cập nhật không hợp lệ.";
const INTERRUPTED: &str = "Tải bản cập nhật bị gián đoạn. Hãy thử lại.";

#[derive(Default)]
struct Runtime {
    phase: Phase,
    destination: Option<PathBuf>,
    update: Option<Update>,
    verified: Option<Vec<u8>>,
    postponed: Option<String>,
    downloaded: u64,
    total: Option<u64>,
    last_check: Option<Instant>,
    error: Option<&'static str>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Current,
    Available,
    Downloading,
    Ready,
    Installing,
}

impl Phase {
    fn working(self) -> bool {
        matches!(self, Self::Checking | Self::Downloading | Self::Installing)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::Current => "current",
            Self::Available => "available",
            Self::Downloading => "downloading",
            Self::Ready => "ready",
            Self::Installing => "installing",
        }
    }
}

pub(super) fn configured(app: &AppHandle) -> bool {
    !cfg!(debug_assertions)
        && !cfg!(feature = "store-msix")
        && app
            .config()
            .plugins
            .0
            .get("updater")
            .and_then(|config| config["pubkey"].as_str())
            .is_some_and(|key| !key.is_empty())
}

#[cfg(windows)]
pub(super) fn install_path() -> Option<PathBuf> {
    use windows::core::w;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let mut data = [0u16; 32768];
    let mut size = (data.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\WattPulse\\Distribution"),
            w!("NsisExecutable"),
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let len = data.iter().position(|ch| *ch == 0)?;
    use std::os::windows::ffi::OsStringExt;
    let registered = PathBuf::from(std::ffi::OsString::from_wide(&data[..len]));
    let running = std::env::current_exe().ok()?.canonicalize().ok()?;
    (registered.is_absolute()
        && registered
            .file_name()?
            .eq_ignore_ascii_case("wattpulse.exe")
        && registered.with_file_name("uninstall.exe").is_file()
        && registered.canonicalize().ok()? == running)
        .then_some(running)
}

#[cfg(target_os = "linux")]
pub(super) fn install_path() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let mount = PathBuf::from(std::env::var_os("APPDIR")?)
        .canonicalize()
        .ok()?;
    let executable = std::env::current_exe().ok()?.canonicalize().ok()?;
    if !path.is_absolute()
        || !mount.starts_with(std::env::temp_dir().canonicalize().ok()?)
        || !mount.file_name()?.to_str()?.starts_with(".mount_")
        || !executable.starts_with(mount.join("usr/bin"))
        || mount.metadata().ok()?.dev() == mount.parent()?.metadata().ok()?.dev()
    {
        return None;
    }
    let path = path.canonicalize().ok()?;
    let mut image = std::fs::File::open(&path).ok()?;
    let mut header = [0; 20];
    image.read_exact(&mut header).ok()?;
    (image.metadata().ok()?.is_file() && valid_payload(&header)).then_some(path)
}

pub(super) fn setup(app: &AppHandle) {
    if channel(app) != Channel::Github {
        return;
    }
    app.manage(Mutex::new(Runtime {
        destination: install_path(),
        ..Runtime::default()
    }));
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        loop {
            if app.state::<SharedState>().quitting.load(Ordering::SeqCst) {
                break;
            }
            if enabled(&app) && !busy(&app) && channel(&app) == Channel::Github {
                let _ = check(&app, true);
            }
            std::thread::sleep(Duration::from_secs(15 * 60));
        }
    });
}

fn enabled(app: &AppHandle) -> bool {
    app.state::<SharedState>()
        .core
        .lock()
        .ok()
        .is_some_and(|core| core.store.settings().automatic_update_checks)
}

// A remote turn can run with zero local CPU/GPU. Process telemetry cannot
// distinguish an idle agent from one awaiting a server response.
fn agent_or_job(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let key = lower.strip_suffix(".exe").unwrap_or(&lower);
    is_explicit_headless_render_or_ai_key(key)
        || matches!(
            key,
            "openai.codex"
                | "codex"
                | "claude"
                | "claude-code"
                | "gemini"
                | "antigravity"
                | "cursor"
                | "windsurf"
                | "opencode"
                | "chatgpt"
                | "llmster"
        )
        || key.starts_with("codex-")
}

fn sample_busy(raw: &RawSensorTick, now: i64) -> bool {
    !(0..=8000).contains(&now.saturating_sub(raw.ts))
        || raw.is_fullscreen_app
        || raw.presentation_mode_active
        || !(0.0..55.0).contains(&raw.cpu_util_pct)
        || !(0.0..45.0).contains(&raw.gpu_util_pct)
        || !(0.0..10.0).contains(&raw.gpu_video_encode_pct)
        || !raw.compute_processes.is_empty()
        || agent_or_job(&raw.foreground_app_key)
        || raw.apps.iter().any(|app| {
            let key = app.app_key.to_ascii_lowercase();
            let foreground = app.is_foreground || key.eq_ignore_ascii_case(&raw.foreground_app_key);
            agent_or_job(&key)
                || agent_or_job(&app.exe_name)
                || (app.category.as_deref() == Some("game") && foreground)
                || is_render_creative_key(&key)
                    && (app.cpu_pct >= 2.0 || app.gpu_pct >= 2.0 || foreground)
        })
}

fn core_busy(core: &AppCore) -> bool {
    let policy = &core.store.settings().power_automation.idle_policy;
    if let Some(idle) = core
        .latest_snapshot
        .as_ref()
        .and_then(|snap| snap.automation.as_ref())
        .and_then(|auto| auto.idle_status.as_ref())
    {
        use crate::types::OrcaPowerStatus::{Idle, Off};
        if idle.system_keep_awake_active
            || !matches!(idle.orca_power_status, None | Some(Idle | Off))
            || idle.system_blockers.iter().any(|b| {
                matches!(
                    b.kind.as_str(),
                    "ai_workload" | "render_workload" | "ambiguous_workload"
                )
            })
        {
            return true;
        }
    }
    core.latest_raw_tick
        .as_ref()
        .is_none_or(|raw| sample_busy(raw, chrono::Local::now().timestamp_millis()))
        || core.automation.update_blocked_by_hold(policy)
}

fn busy(app: &AppHandle) -> bool {
    let state = app.state::<SharedState>();
    state.quitting.load(Ordering::SeqCst)
        || state.core.lock().ok().is_none_or(|core| core_busy(&core))
}

pub(super) fn snapshot(app: &AppHandle, status: &mut Status) {
    let Some(runtime) = app.try_state::<Mutex<Runtime>>() else {
        return;
    };
    let state = runtime.lock().unwrap();
    status.phase = state.phase.label();
    status.version = state.update.as_ref().map(|update| update.version.clone());
    status.notes = state.update.as_ref().and_then(|update| update.body.clone());
    status.postponed = status.version.is_some() && status.version == state.postponed;
    status.downloaded = state.downloaded;
    status.total = state.total;
    status.error = state.error;
}

fn publish(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit("wattpulse:update", super::status(app));
    }
}

pub(super) fn act(app: &AppHandle, action: &str) -> Result<(), &'static str> {
    let runtime = app.try_state::<Mutex<Runtime>>().ok_or(INVALID)?;
    match action {
        "check" => check(app, false),
        "download" => download(app),
        "restart" => install(app),
        "later" => {
            let mut state = runtime.lock().unwrap();
            if !state.phase.working() {
                state.postponed = state.update.as_ref().map(|update| update.version.clone());
            }
            drop(state);
            publish(app);
            Ok(())
        }
        _ => Err(INVALID),
    }
}

fn check(app: &AppHandle, automatic: bool) -> Result<(), &'static str> {
    let runtime = app.try_state::<Mutex<Runtime>>().ok_or(INVALID)?;
    {
        let mut state = runtime.lock().unwrap();
        if state.phase.working() || state.phase == Phase::Ready {
            return Ok(());
        }
        if automatic
            && state
                .last_check
                .is_some_and(|time| time.elapsed() < Duration::from_secs(12 * 3600))
        {
            return Ok(());
        }
        if !automatic {
            state.postponed = None;
        }
        state.phase = Phase::Checking;
        state.last_check = Some(Instant::now());
        state.error = None;
    }
    publish(app);
    let result = fetch_update(app);
    let keep = !automatic || enabled(app);
    let mut state = runtime.lock().unwrap();
    state.phase = Phase::Idle;
    state.update = None;
    if keep {
        match result {
            Ok(Some(update)) => {
                state.update = Some(update);
                state.phase = Phase::Available;
            }
            Ok(None) => state.phase = Phase::Current,
            Err(error) if !automatic => state.error = Some(error),
            Err(_) => {}
        }
    }
    drop(state);
    publish(app);
    Ok(())
}

fn fetch_update(app: &AppHandle) -> Result<Option<Update>, &'static str> {
    let feed =
        Url::parse(&format!("{REPO}/releases/latest/download/latest.json")).map_err(|_| INVALID)?;
    let Some(response) = get(&feed, Duration::from_secs(15), true)? else {
        return Ok(None);
    };
    let manifest: Value = serde_json::from_slice(&read_body(response, META_LIMIT, |_, _| {})?)
        .map_err(|_| INVALID)?;
    if !valid_manifest(&manifest, &app.package_info().version, TARGET)? {
        return Ok(None);
    }
    let path = app
        .state::<Mutex<Runtime>>()
        .lock()
        .unwrap()
        .destination
        .clone()
        .ok_or(INVALID)?;
    if install_path().as_ref() != Some(&path) {
        return Err(INVALID);
    }
    app.updater_builder()
        .endpoints(vec![feed])
        .map_err(|_| INVALID)?
        .target(TARGET)
        .executable_path(path)
        .build()
        .map_err(|_| INVALID)?
        .restore_update(manifest)
        .map_err(|_| INVALID)
}

fn stable(raw: &str) -> Option<Version> {
    let version = Version::parse(raw).ok()?;
    (version.pre.is_empty() && version.build.is_empty()).then_some(version)
}

fn valid_manifest(value: &Value, current: &Version, target: &str) -> Result<bool, &'static str> {
    let release = value["version"].as_str().and_then(stable).ok_or(INVALID)?;
    if release <= *current || !current.pre.is_empty() {
        return Ok(false);
    }
    if value.get("notes").is_some_and(|notes| {
        notes.as_str().is_none_or(|body| {
            body.len() > 4096
                || body
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                || body.contains([
                    '\u{202a}', '\u{202b}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
                    '\u{2068}', '\u{2069}',
                ])
        })
    }) || value["pub_date"]
        .as_str()
        .and_then(|date| chrono::DateTime::parse_from_rfc3339(date).ok())
        .is_none()
    {
        return Err(INVALID);
    }
    let entry = &value["platforms"][target];
    let file = match target {
        "windows-x86_64-nsis" => format!("WattPulse_{release}_x64-setup.exe"),
        "linux-x86_64-appimage" => format!("WattPulse_{release}_amd64.AppImage"),
        _ => return Err(INVALID),
    };
    let expected = format!("{REPO}/releases/download/v{release}/{file}");
    if entry["url"].as_str() != Some(expected.as_str()) {
        return Err(INVALID);
    }
    use base64::Engine;
    if !entry["signature"].as_str().is_some_and(|signature| {
        signature.len() <= 2048
            && base64::engine::general_purpose::STANDARD
                .decode(signature)
                .is_ok_and(|decoded| {
                    std::str::from_utf8(&decoded).is_ok_and(|text| {
                        text.starts_with("untrusted comment: ")
                            && text.lines().nth(2).is_some_and(|line| {
                                line.starts_with("trusted comment: ")
                                    && line
                                        .split('\t')
                                        .any(|field| field == format!("file:{file}"))
                            })
                    })
                })
    }) {
        return Err(INVALID);
    }
    Ok(true)
}

fn allowed_redirect(url: &Url, metadata: bool) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
        && (matches!(
            url.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        ) || (metadata
            && url.host_str() == Some("github.com")
            && url.query().is_none()
            && url
                .path()
                .strip_prefix("/Kazuken123/WattPulse/releases/download/v")
                .and_then(|path| path.strip_suffix("/latest.json"))
                .and_then(stable)
                .is_some()))
}

fn get(
    url: &Url,
    timeout: Duration,
    metadata: bool,
) -> Result<Option<ureq::Response>, &'static str> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(timeout)
        .build();
    let mut url = url.clone();
    for _ in 0..3 {
        let response = match agent.get(url.as_str()).call() {
            Ok(response) => response,
            Err(ureq::Error::Status(404, _)) if metadata => return Ok(None),
            Err(_) => return Err(OFFLINE),
        };
        match response.status() {
            200 => return Ok(Some(response)),
            301 | 302 | 303 | 307 | 308 => {
                url = response
                    .header("Location")
                    .and_then(|next| url.join(next).ok())
                    .filter(|next| allowed_redirect(next, metadata))
                    .ok_or(INVALID)?;
            }
            _ => return Err(INVALID),
        }
    }
    Err(INVALID)
}

fn read_body(
    response: ureq::Response,
    limit: usize,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<Vec<u8>, &'static str> {
    let total = response
        .header("Content-Length")
        .and_then(|length| length.parse::<u64>().ok());
    if total.is_some_and(|length| length > limit as u64) {
        return Err(INVALID);
    }
    let mut reader = response.into_reader();
    let mut buffer = [0; 32 * 1024];
    let mut bytes = Vec::new();
    loop {
        let count = reader.read(&mut buffer).map_err(|_| INTERRUPTED)?;
        if count == 0 {
            break;
        }
        if bytes.len() + count > limit {
            return Err(INVALID);
        }
        bytes.extend_from_slice(&buffer[..count]);
        progress(bytes.len() as u64, total);
    }
    if total.is_some_and(|length| length != bytes.len() as u64) {
        return Err(INTERRUPTED);
    }
    Ok(bytes)
}

fn valid_payload(bytes: &[u8]) -> bool {
    #[cfg(windows)]
    {
        if !bytes.starts_with(b"MZ") {
            return false;
        }
        let Some(offset) = bytes.get(60..64) else {
            return false;
        };
        let pe = u32::from_le_bytes(offset.try_into().unwrap()) as usize;
        // NSIS uses a 32-bit installer stub even for x64 application bundles.
        bytes.get(pe..pe.saturating_add(6)) == Some(b"PE\0\0\x4c\x01")
            || bytes.get(pe..pe.saturating_add(6)) == Some(b"PE\0\0\x64\x86")
    }
    #[cfg(target_os = "linux")]
    {
        bytes.starts_with(b"\x7fELF\x02\x01")
            && bytes.get(8..11) == Some(b"AI\x02")
            && bytes.get(18..20) == Some(&[62, 0])
    }
}

fn download(app: &AppHandle) -> Result<(), &'static str> {
    if busy(app) {
        return Err(BUSY);
    }
    let runtime = app.state::<Mutex<Runtime>>();
    let update = {
        let mut state = runtime.lock().unwrap();
        if state.phase != Phase::Available {
            return Err(INVALID);
        }
        let update = state.update.clone().ok_or(INVALID)?;
        state.phase = Phase::Downloading;
        state.error = None;
        state.downloaded = 0;
        state.total = None;
        update
    };
    publish(app);
    let result = (|| {
        let response =
            get(&update.download_url, Duration::from_secs(300), false)?.ok_or(OFFLINE)?;
        let mut last = Instant::now();
        let bytes = read_body(response, ARTIFACT_LIMIT, |downloaded, total| {
            if last.elapsed() >= Duration::from_millis(300) {
                let mut state = runtime.lock().unwrap();
                state.downloaded = downloaded;
                state.total = total;
                drop(state);
                publish(app);
                last = Instant::now();
            }
        })?;
        if !valid_payload(&bytes) {
            return Err(INVALID);
        }
        update.verify(&bytes).map_err(|_| INVALID)?;
        Ok(bytes)
    })();
    let mut state = runtime.lock().unwrap();
    match result {
        Ok(bytes) => {
            state.verified = Some(bytes);
            state.phase = Phase::Ready;
        }
        Err(error) => {
            state.error = Some(error);
            state.phase = Phase::Available;
        }
    }
    drop(state);
    publish(app);
    Ok(())
}

fn handoff(
    core: &mut AppCore,
    blocked: impl Fn(&AppCore) -> bool,
    launch: impl FnOnce() -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if blocked(core) {
        return Err(BUSY);
    }
    core.store
        .flush_for_update()
        .map_err(|_| "Không lưu được lịch sử. Hãy thử lại.")?;
    // The monitor can change independently of the writer while SQLite is busy.
    if blocked(core) {
        return Err(BUSY);
    }
    core.automation.restore_all_mitigated_apps();
    if blocked(core) {
        return Err(BUSY);
    }
    // No pre-emptive power release. Windows exits on successful NSIS handoff;
    // Linux cleans up on exit. A failed install must leave the monitor running.
    launch()
}

fn install_ready(
    runtime: &Mutex<Runtime>,
    attempt: impl FnOnce(&Update, &[u8], &std::path::Path) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let (update, bytes, destination) = {
        let mut state = runtime.lock().unwrap();
        if state.phase != Phase::Ready {
            return Err(INVALID);
        }
        let destination = state.destination.clone().ok_or(INVALID)?;
        let update = state.update.clone().ok_or(INVALID)?;
        let bytes = state.verified.take().ok_or(INVALID)?;
        state.phase = Phase::Installing;
        state.error = None;
        (update, bytes, destination)
    };
    if let Err(error) = attempt(&update, &bytes, &destination) {
        let mut state = runtime.lock().unwrap();
        state.phase = Phase::Ready;
        state.verified = Some(bytes);
        state.error = Some(error);
        return Err(error);
    }
    Ok(())
}

fn install(app: &AppHandle) -> Result<(), &'static str> {
    let focused = || {
        app.get_webview_window("main")
            .is_some_and(|window| window.is_focused().unwrap_or(false))
    };
    if !focused() || busy(app) {
        return Err(BUSY);
    }
    let runtime = app.state::<Mutex<Runtime>>();
    let result = install_ready(&runtime, |update, bytes, destination| {
        publish(app);
        let state = app.state::<SharedState>();
        // Avoid a synchronous window RPC while holding the main thread's core lock.
        if !focused() {
            return Err(BUSY);
        }
        let mut core = state.core.try_lock().map_err(|_| BUSY)?;
        handoff(
            &mut core,
            |core| {
                state.quitting.load(Ordering::SeqCst)
                    || install_path().as_deref() != Some(destination)
                    || crate::sensors::update_process_busy(agent_or_job)
                    || core_busy(core)
            },
            || {
                update
                    .install(bytes)
                    .map_err(|_| "Không cài được bản cập nhật. Hãy thử lại.")?;
                state.quitting.store(true, Ordering::SeqCst);
                Ok(())
            },
        )
    });
    if result.is_ok() {
        app.restart();
    }
    publish(app);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use std::net::TcpListener;

    fn feed(version: &str) -> Value {
        use base64::Engine;
        let file = format!("WattPulse_{version}_x64-setup.exe");
        let signature = base64::engine::general_purpose::STANDARD.encode(
            format!("untrusted comment: fixture\nplaceholder\ntrusted comment: timestamp:0\tfile:{file}\tversion:{version}\nplaceholder\n"),
        );
        json!({
            "version": version,
            "pub_date": "2026-12-31T00:00:00Z",
            "notes": "<script>plain text</script>",
            "platforms": {
                "windows-x86_64-nsis": {
                    "url": format!("{REPO}/releases/download/v{version}/{file}"),
                    "signature": signature
                }
            }
        })
    }

    #[test]
    fn updater_requires_exact_channel_and_architecture() {
        let current = Version::new(2, 2, 0);
        assert_eq!(
            valid_manifest(&feed("2.2.1"), &current, "windows-x86_64-nsis"),
            Ok(true)
        );
        for wrong in [
            "windows-aarch64-nsis",
            "windows-x86_64-msi",
            "linux-x86_64-appimage",
        ] {
            assert_eq!(
                valid_manifest(&feed("2.2.1"), &current, wrong),
                Err(INVALID)
            );
        }
    }

    #[test]
    fn updater_rejects_old_prerelease_and_invalid_metadata() {
        let current = Version::new(2, 2, 0);
        let target = "windows-x86_64-nsis";
        assert_eq!(valid_manifest(&feed("2.2.0"), &current, target), Ok(false));
        assert_eq!(valid_manifest(&feed("2.1.9"), &current, target), Ok(false));
        assert_eq!(
            valid_manifest(&feed("2.2.1-rc.1"), &current, target),
            Err(INVALID)
        );
        let mut bad = feed("2.2.1");
        bad["platforms"][target]["url"] = json!("https://example.invalid/setup.exe");
        assert_eq!(valid_manifest(&bad, &current, target), Err(INVALID));
        let mut bad = feed("2.2.1");
        bad["notes"] = json!("\u{202e}");
        assert_eq!(valid_manifest(&bad, &current, target), Err(INVALID));
    }

    #[test]
    fn updater_only_redirects_to_official_release_assets() {
        let permitted = format!("{REPO}/releases/download/v2.2.1/latest.json");
        assert!(allowed_redirect(&Url::parse(&permitted).unwrap(), true));
        assert!(!allowed_redirect(&Url::parse(&permitted).unwrap(), false));
        for wrong in [
            "https://github.com/kazuken123/another/releases/download/v2.2.1/latest.json",
            "http://release-assets.githubusercontent.com/asset",
            "https://release-assets.githubusercontent.com.example.com/asset",
            "https://user:password@release-assets.githubusercontent.com/asset",
        ] {
            assert!(!allowed_redirect(&Url::parse(wrong).unwrap(), true));
        }
    }

    #[test]
    fn updater_handles_offline_no_update_and_interrupted_download() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = Url::parse(&format!("http://{}", server.local_addr().unwrap())).unwrap();
        let worker = std::thread::spawn(move || {
            for reply in [
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\nshort",
            ] {
                let (mut stream, _) = server.accept().unwrap();
                let mut request = [0; 2048];
                stream.read(&mut request).unwrap();
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        let timeout = Duration::from_secs(2);
        assert!(get(&endpoint, timeout, true).unwrap().is_none());
        let response = get(&endpoint, timeout, false).unwrap().unwrap();
        assert_eq!(read_body(response, 100, |_, _| {}), Err(INTERRUPTED));
        worker.join().unwrap();
        assert!(matches!(get(&endpoint, timeout, true), Err(OFFLINE)));
    }

    fn restore(key: &str, manifest: Value) -> Update {
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            json!({ "pubkey": key.trim(), "requireSignedVersion": true }),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        app.updater_builder()
            .endpoints(vec![Url::parse(REPO).unwrap()])
            .unwrap()
            .target(TARGET)
            .executable_path(std::env::current_exe().unwrap())
            .build()
            .unwrap()
            .restore_update(manifest)
            .unwrap()
            .unwrap()
    }

    fn demo(key: &str, version: &str) -> Update {
        restore(
            key,
            json!({
                "version": version,
                "platforms": { TARGET: {
                    "url": format!("{REPO}/releases/download/v2.2.1/demo"),
                    "signature": include_str!("../../tests/fixtures/updater/payload.sig").trim(),
                }}
            }),
        )
    }

    // Reads only local artifacts, with the same platform selection, size limits,
    // header checks and Tauri verification as the download path. Never installs.
    #[test]
    #[ignore = "requires disposable signed A/B bundles from scripts/rehearse-updater.mjs"]
    fn updater_offline_bundles() {
        fn download_fixture(path: PathBuf, limit: usize) -> Vec<u8> {
            let bytes = std::fs::read(path).unwrap();
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            let endpoint = Url::parse(&format!("http://{}", server.local_addr().unwrap())).unwrap();
            let worker = std::thread::spawn(move || {
                let (mut stream, _) = server.accept().unwrap();
                let mut request = [0; 2048];
                stream.read(&mut request).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
                stream.write_all(&bytes).unwrap();
            });
            let response = get(&endpoint, Duration::from_secs(30), false)
                .unwrap()
                .unwrap();
            let result = read_body(response, limit, |_, _| {}).unwrap();
            worker.join().unwrap();
            result
        }
        let dir = PathBuf::from(std::env::var_os("WATTPULSE_TEST_BUNDLES").unwrap());
        let key = std::fs::read_to_string(dir.join("demo.pub")).unwrap();
        let wrong = include_str!("../../tests/fixtures/updater/wrong.key.pub");
        let mut current = Version::new(2, 2, 0);
        for version in ["2.2.1", "2.2.2"] {
            let raw = download_fixture(dir.join(format!("{version}.json")), META_LIMIT);
            let manifest: Value = serde_json::from_slice(&raw).unwrap();
            assert_eq!(manifest["version"], version);
            assert_eq!(valid_manifest(&manifest, &current, TARGET), Ok(true));
            let update = restore(&key, manifest.clone());
            let file = update
                .download_url
                .path_segments()
                .unwrap()
                .next_back()
                .unwrap();
            let mut bytes = download_fixture(dir.join(file), ARTIFACT_LIMIT);
            assert!(bytes.len() <= ARTIFACT_LIMIT && valid_payload(&bytes));
            update.verify(&bytes).unwrap();
            assert!(restore(wrong, manifest.clone()).verify(&bytes).is_err());
            *bytes.last_mut().unwrap() ^= 1;
            assert!(update.verify(&bytes).is_err());
            current = Version::parse(version).unwrap();
            assert_eq!(valid_manifest(&manifest, &current, TARGET), Ok(false));
        }
    }

    #[test]
    fn updater_rejects_quiet_jobs_and_stale_samples() {
        let mut raw = RawSensorTick {
            ts: 10000,
            ..Default::default()
        };
        assert!(!sample_busy(&raw, 10000));
        assert!(sample_busy(&raw, 18001));
        assert!(sample_busy(&raw, 9999));
        for key in [
            "Codex.exe",
            "openai.codex",
            "claude",
            "gemini",
            "Antigravity",
            "ollama",
            "ffmpeg",
        ] {
            raw.apps = vec![crate::types::AppLiveMetric {
                app_key: key.into(),
                ..Default::default()
            }];
            assert!(sample_busy(&raw, 10000), "{key}");
        }
        raw.apps[0].app_key = "node".into();
        assert!(!sample_busy(&raw, 10000));
        raw.apps[0].exe_name = "CODEX.EXE".into();
        assert!(sample_busy(&raw, 10000));
    }

    #[test]
    fn updater_verifies_demo_signature_payload_key_and_signed_version() {
        let key = include_str!("../../tests/fixtures/updater/demo.key.pub");
        let wrong = include_str!("../../tests/fixtures/updater/wrong.key.pub");
        let payload = include_bytes!("../../tests/fixtures/updater/payload");
        let update = demo(key, "2.2.1");
        assert!(update.verify(payload).is_ok());
        assert!(update.verify(b"modified payload").is_err());
        assert!(demo(wrong, "2.2.1").verify(payload).is_err());
        assert!(demo(key, "2.2.2").verify(payload).is_err());
    }

    #[test]
    fn updater_rechecks_live_holds_preserves_wal_and_retries_only_on_request() {
        use crate::types::{ActiveAlertItem, OrcaPowerStatus::*};
        use std::cell::Cell;
        use std::sync::{atomic::AtomicBool, Arc};
        #[derive(Clone, Default)]
        struct Holds {
            lease: Arc<Mutex<Option<crate::types::OrcaPowerStatus>>>,
            compute: Arc<AtomicBool>,
        }
        impl crate::automation::SystemController for Holds {
            fn orca_power_status(&self) -> Option<crate::types::OrcaPowerStatus> {
                *self.lease.lock().unwrap()
            }
            fn system_keep_awake_active(&self) -> bool {
                self.compute.load(Ordering::SeqCst)
            }
            fn configure_orca_power(&self, _: bool) {
                panic!("must not stop the monitor")
            }
            fn set_display_keep_awake(&self, _: bool) {
                panic!("must not release the hold")
            }
            fn set_power_plan(&self, _: &str) -> bool {
                unreachable!()
            }
            fn set_refresh_rate(&self, _: u32) -> Option<u32> {
                unreachable!()
            }
            fn set_app_eco(&self, _: &str, _: bool) -> usize {
                unreachable!()
            }
            fn set_app_freeze(&self, _: &str, _: bool) -> usize {
                unreachable!()
            }
            fn trigger_monitor_off(&self) -> bool {
                unreachable!()
            }
            fn trigger_sleep(&self) -> bool {
                unreachable!()
            }
            fn trigger_shutdown_nonforced(&self) -> bool {
                unreachable!()
            }
            fn send_toast(&self, _: &ActiveAlertItem, _: &str) {
                unreachable!()
            }
        }

        let key = include_str!("../../tests/fixtures/updater/demo.key.pub");
        let bytes = include_bytes!("../../tests/fixtures/updater/payload");
        let update = demo(key, "2.2.1");
        update.verify(bytes).unwrap();
        let runtime = Mutex::new(Runtime {
            phase: Phase::Ready,
            destination: Some(std::env::current_exe().unwrap()),
            update: Some(update),
            verified: Some(bytes.to_vec()),
            ..Default::default()
        });
        let dir = std::env::temp_dir().join(format!(
            "wattpulse-updater-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir(&dir).unwrap();
        let holds = Holds::default();
        let mut core = AppCore {
            store: crate::EnergyStore::open(&dir).unwrap(),
            automation: crate::PowerAutomationEngine::new(Box::new(holds.clone())),
            hud_scene: Default::default(),
            last_gpu_encode_pct: 0.0,
            latest_raw_tick: None,
            latest_snapshot: None,
            latest_smart_plug: None,
        };
        *holds.lease.lock().unwrap() = Some(Off);
        assert!(core_busy(&core));
        let raw = RawSensorTick {
            ts: chrono::Local::now().timestamp_millis(),
            ..Default::default()
        };
        core.store.record_tick(&raw, None);
        core.latest_raw_tick = Some(raw);
        assert!(!core_busy(&core));
        holds.compute.store(true, Ordering::SeqCst);
        assert!(core_busy(&core));
        holds.compute.store(false, Ordering::SeqCst);
        core.store
            .settings_mut()
            .power_automation
            .idle_policy
            .keep_system_awake_for_orca = true;
        if cfg!(windows) {
            assert!(core_busy(&core));
            *holds.lease.lock().unwrap() = None;
            assert!(core_busy(&core));
        }
        for lease in [Starting, Unavailable, Battery, RequestFailed, Holding] {
            *holds.lease.lock().unwrap() = Some(lease);
            assert!(core_busy(&core), "{lease:?}");
        }

        let db = rusqlite::Connection::open(dir.join("wattpulse.db")).unwrap();
        db.execute_batch(
            "CREATE TRIGGER fail_flush BEFORE INSERT ON meta
            BEGIN SELECT RAISE(ABORT, 'synthetic write failure'); END;",
        )
        .unwrap();
        *holds.lease.lock().unwrap() = Some(Idle);
        let error = install_ready(&runtime, |_, _, _| {
            handoff(&mut core, core_busy, || {
                panic!("launched after failed flush")
            })
        })
        .unwrap_err();
        assert!(error.contains("lịch sử"));
        assert!(runtime.lock().unwrap().phase == Phase::Ready);
        db.execute_batch("DROP TRIGGER fail_flush; BEGIN; SELECT * FROM days;")
            .unwrap();
        std::fs::write(dir.join("history.bak"), b"backup").unwrap();
        core.store.settings_mut().automatic_update_checks = true;
        let launches = Cell::new(0);
        *holds.lease.lock().unwrap() = Some(Idle);
        let checks = Cell::new(0);
        let attempt = |core: &mut AppCore, start_work: bool| {
            install_ready(&runtime, |update, data, _| {
                update.verify(data).unwrap();
                handoff(
                    core,
                    |core| {
                        checks.set(checks.get() + 1);
                        if start_work && checks.get() == 2 {
                            *holds.lease.lock().unwrap() = Some(Holding);
                        }
                        core_busy(core)
                    },
                    || {
                        launches.set(launches.get() + 1);
                        Ok(())
                    },
                )
            })
        };
        assert_eq!(attempt(&mut core, true), Err(BUSY));
        assert_eq!(checks.get(), 2);
        assert_eq!(attempt(&mut core, false), Err(BUSY));
        assert_eq!(launches.get(), 0);
        assert_eq!(*holds.lease.lock().unwrap(), Some(Holding));
        assert!(runtime.lock().unwrap().phase == Phase::Ready);
        assert_eq!(
            runtime.lock().unwrap().verified.as_deref(),
            Some(bytes.as_slice())
        );
        for suffix in ["wal", "shm"] {
            assert!(
                dir.join(format!("wattpulse.db-{suffix}"))
                    .metadata()
                    .unwrap()
                    .len()
                    > 0
            );
        }
        *holds.lease.lock().unwrap() = Some(Idle);
        assert_eq!(launches.get(), 0);
        assert_eq!(
            install_ready(&runtime, |_, _, _| {
                handoff(&mut core, core_busy, || Err("synthetic launch failure"))
            }),
            Err("synthetic launch failure")
        );
        assert!(runtime.lock().unwrap().phase == Phase::Ready);
        assert_eq!(attempt(&mut core, false), Ok(()));
        assert_eq!(launches.get(), 1);
        drop(core);
        let reopened = crate::EnergyStore::open(&dir).unwrap();
        assert!(reopened.settings().automatic_update_checks);
        assert_eq!(reopened.build_history_payload().days.len(), 1);
        assert_eq!(std::fs::read(dir.join("history.bak")).unwrap(), b"backup");
        drop(reopened);
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
