use super::{channel, Channel, Status};
use crate::{app_catalog::is_render_creative_key, idle_policy::is_ai_workload_key, SharedState};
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

fn busy(app: &AppHandle) -> bool {
    app.state::<SharedState>()
        .core
        .lock()
        .ok()
        .is_none_or(|core| {
            core.latest_raw_tick.as_ref().is_none_or(|raw| {
                let age = chrono::Local::now().timestamp_millis() - raw.ts;
                !(0..=8000).contains(&age)
                    || raw.is_fullscreen_app
                    || raw.presentation_mode_active
                    || raw.cpu_util_pct >= 55.0
                    || raw.gpu_util_pct >= 45.0
                    || raw.gpu_video_encode_pct >= 10.0
                    || !raw.compute_processes.is_empty()
                    || raw.apps.iter().any(|app| {
                        let key = app.app_key.to_ascii_lowercase();
                        (app.category.as_deref() == Some("game") && key == raw.foreground_app_key)
                            || (is_ai_workload_key(&key) || is_render_creative_key(&key))
                                && (app.cpu_pct >= 2.0
                                    || app.gpu_pct >= 2.0
                                    || key == raw.foreground_app_key)
                    })
            })
        })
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

fn install(app: &AppHandle) -> Result<(), &'static str> {
    if busy(app)
        || !app
            .get_webview_window("main")
            .is_some_and(|window| window.is_focused().unwrap_or(false))
    {
        return Err(BUSY);
    }
    let runtime = app.state::<Mutex<Runtime>>();
    let (update, bytes) = {
        let mut state = runtime.lock().unwrap();
        if state.phase != Phase::Ready || install_path() != state.destination {
            return Err(INVALID);
        }
        let update = state.update.clone().ok_or(INVALID)?;
        let bytes = state.verified.take().ok_or(INVALID)?;
        state.phase = Phase::Installing;
        state.error = None;
        (update, bytes)
    };
    publish(app);
    let state = app.state::<SharedState>();
    let result = state.core.lock().map_err(|_| INVALID).and_then(|mut core| {
        core.store
            .flush_for_update()
            .map_err(|_| "Không lưu được lịch sử. Hãy thử lại.")?;
        core.automation.release_keep_awake_on_exit();
        core.automation.restore_all_mitigated_apps();
        // Keep the writer locked through installer handoff and AppImage replacement.
        update
            .install(&bytes)
            .map_err(|_| "Không cài được bản cập nhật. Hãy thử lại.")?;
        state.quitting.store(true, Ordering::SeqCst);
        Ok(())
    });
    if let Err(error) = result {
        let mut runtime = runtime.lock().unwrap();
        runtime.phase = Phase::Ready;
        runtime.verified = Some(bytes);
        runtime.error = Some(error);
        drop(runtime);
        publish(app);
    } else {
        app.restart();
    }
    Ok(())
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

    #[test]
    fn updater_verifies_demo_signature_payload_key_and_signed_version() {
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context
            .config_mut()
            .plugins
            .0
            .insert("updater".into(), json!({ "pubkey": "" }));
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        let restore = |key: &str, version: &str| {
            let signature = include_str!("../../tests/fixtures/updater/payload.sig").trim();
            let manifest = json!({
                "version": version,
                "platforms": { TARGET: {
                    "url": format!("{REPO}/releases/download/v2.2.1/demo"),
                    "signature": signature,
                }}
            });
            app.updater_builder()
                .endpoints(vec![Url::parse(REPO).unwrap()])
                .unwrap()
                .target(TARGET)
                .executable_path(std::env::current_exe().unwrap())
                .pubkey(key.trim())
                .build()
                .unwrap()
                .restore_update(manifest)
                .unwrap()
                .unwrap()
        };
        let key = include_str!("../../tests/fixtures/updater/demo.key.pub");
        let wrong = include_str!("../../tests/fixtures/updater/wrong.key.pub");
        let payload = include_bytes!("../../tests/fixtures/updater/payload");
        let update = restore(key, "2.2.1");
        assert!(update.verify(payload).is_ok());
        assert!(update.verify(b"modified payload").is_err());
        assert!(restore(wrong, "2.2.1").verify(payload).is_err());
        assert!(restore(key, "2.2.2").verify(payload).is_err());
    }
}
