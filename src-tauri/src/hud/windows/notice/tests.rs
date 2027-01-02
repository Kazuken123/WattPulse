use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, IsWindowVisible,
};

fn sample(id: &str, critical: bool) -> Arc<Notice> {
    Arc::new(Notice {
        created: Instant::now(),
        alert: ActiveAlertItem {
            id: id.into(),
            title: if id == "test-alert" {
                "Đã nhận thông báo thử!"
            } else if critical {
                "Đã chạm hạn mức điện ngày"
            } else {
                "Đã dùng 80% hạn mức ngày"
            }
            .into(),
            body: if id == "test-alert" {
                "Mình sẽ nhắc lại sau 20 phút."
            } else if critical {
                "32500 ₫ / 30000 ₫ · 9,45 kWh"
            } else {
                "Hôm nay · 24000 ₫ / 30000 ₫"
            }
            .into(),
            severity: if critical { "critical" } else { "warning" }.into(),
            reminder_interval_min: 15,
            ..Default::default()
        },
        mode: if critical { "ultra" } else { "eco" }.into(),
    })
}

#[test]
fn duplicates_never_restart_the_animation_and_bursts_are_bounded() {
    let mut q = Queue::default();
    let first = sample("test-alert", false);
    q.enqueue(first.clone());
    q.visible = Some(first.alert.id.clone());
    for i in 0..40 {
        q.enqueue(sample("test-alert", false));
        q.enqueue(sample(&format!("vampire:{i}"), false));
    }
    assert!(Arc::ptr_eq(&first, &q.items[0]));
    assert_eq!(q.items.len(), 2);
    assert_eq!(q.items[1].alert.id, "vampire:39");
    for i in 0..10 {
        q.enqueue(sample(&i.to_string(), false));
    }
    q.enqueue(sample("time100", true));
    q.enqueue(sample("daily100", true));
    assert_eq!(q.items.len(), LIMIT);
    assert_eq!(q.items[0].alert.id, "time100");
    assert_eq!(q.items[1].alert.id, "daily100");
}

#[test]
fn power_warning_preempts_everything_and_withdrawals_survive_resume() {
    let n = Notifications::default();
    n.sync(true, true);
    n.send(&sample("daily80", false).alert, "balanced");
    n.send(&sample("daily100", true).alert, "balanced");
    assert!(n.current().is_none());
    n.withdraw("daily80");
    n.sync(true, false);
    assert_eq!(n.current().unwrap().alert.id, "daily100");
    n.sync(false, false);
    assert!(n.current().is_none());
}

#[test]
fn reduced_motion_is_still_and_the_slow_sway_stops_at_exit() {
    let exit = 7320;
    for ms in [0, 350, 650, 820, 2840, exit - 1] {
        let p = Pose::at(ms, exit, false, false).unwrap();
        assert!(p.ready);
        assert_eq!((p.next_ms, p.alpha), (exit, 1.0));
    }
    assert!(Pose::at(exit, exit, false, false).is_none());
    let mut ms = 0;
    let mut frames = 0;
    while let Some(p) = Pose::at(ms, exit, true, false) {
        assert!(p.next_ms > ms);
        if ms >= art::ENTER && ms < exit {
            assert!(p.next_ms - ms <= 60);
            for action in [Action::Close, Action::Open, Action::Dismiss] {
                let (cx, cy) = p.action_center(action);
                assert_eq!(p.hit(cx, cy), Some(action));
            }
        }
        ms = p.next_ms;
        frames += 1;
    }
    assert!((160..=230).contains(&frames));
    assert!((7800..7830).contains(&ms));
}

#[test]
fn fits_negative_monitor_coordinates_and_reserves_taskbar_and_controls() {
    let screen = RECT {
        left: -1920,
        top: -100,
        right: 0,
        bottom: 980,
    };
    let work = RECT {
        bottom: 920,
        ..screen
    };
    assert!(fullscreen(screen, screen, WS_POPUP.0));
    assert!(!fullscreen(work, screen, WS_POPUP.0));
    assert!(!fullscreen(screen, screen, WS_MAXIMIZE.0 | WS_THICKFRAME.0));
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
        let pos = Placement::new(work, scale).unwrap();
        assert_eq!(pos.x + (WIDTH * scale).ceil() as i32, work.right);
        assert_eq!(pos.y + (HEIGHT * scale) as i32, 920);
        assert!(pos.y >= work.top);
    }
    assert!(Placement::new(RECT::default(), 1.0).is_none());
    assert_eq!(art::hit(180., 20.), None);
    assert_eq!(art::hit(240., 21.), Some(Action::Close));
    assert_eq!(art::hit(70., 91.), Some(Action::Open));
    assert_eq!(art::hit(195., 91.), Some(Action::Dismiss));
}

#[test]
fn quiet_keeps_the_latest_notice_and_native_delivery_is_bounded() {
    let notices = Notifications::default();
    let mut presenter = Presenter {
        notices: notices.clone(),
        sign: None,
        failed: None,
    };
    let data = Mutex::new(HudRenderData::default());
    let reminder = sample("quiet", false);
    notices.0.lock().unwrap().enqueue(reminder.clone());
    unsafe {
        presenter.present(reminder, Err(Blocked::Quiet), &data);
    }
    let fresh = sample("quiet", false);
    notices.0.lock().unwrap().enqueue(fresh.clone());
    assert!(Arc::ptr_eq(&fresh, &notices.current().unwrap()));
    assert!(presenter.sign.is_none());
    assert!(!FALLBACK.lock().unwrap().iter().any(|id| id == "quiet"));
    unsafe {
        presenter.present(fresh, Err(Blocked::Native), &data);
    }
    assert!(notices.current().is_none());
    let next = sample("second", false);
    notices.0.lock().unwrap().enqueue(next.clone());
    unsafe {
        presenter.present(next, Err(Blocked::Native), &data);
    }
    assert_eq!(notices.current().unwrap().alert.id, "second");
    let urgent = sample("urgent", true);
    notices.0.lock().unwrap().enqueue(urgent.clone());
    unsafe {
        presenter.present(urgent, Err(Blocked::Quiet), &data);
    }
    assert_eq!(notices.current().unwrap().alert.id, "second");
    let fallbacks = FALLBACK.lock().unwrap();
    for id in ["quiet", "urgent"] {
        assert_eq!(fallbacks.iter().filter(|a| a.as_str() == id).count(), 1);
    }
    assert!(!fallbacks.iter().any(|a| a == "second"));
}

static FALLBACK: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SFX_CUES: Mutex<Vec<sfx::SfxCue>> = Mutex::new(Vec::new());

pub(super) fn intercept_fallback(alert: &ActiveAlertItem) -> bool {
    FALLBACK.lock().unwrap().push(alert.id.clone());
    true // Native tests never send to the user's Action Center.
}

pub(super) fn record_sfx(cue: sfx::SfxCue) {
    SFX_CUES.lock().unwrap().push(cue);
}

#[test]
fn hud_priority_anchors_fullscreen_notices_to_monitor_corner_without_suppression() {
    let monitor = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let work = RECT {
        bottom: 1032,
        ..monitor
    };
    let normal_rect = notice_rect(work, monitor, false);
    assert_eq!(normal_rect.bottom, 1032);
    let fs_rect = notice_rect(work, monitor, true);
    assert_eq!(fs_rect.bottom, 1080);

    let pos_fs = Placement::new(fs_rect, 1.0).unwrap();
    assert_eq!(pos_fs.x + WIDTH.ceil() as i32, 1920);
    assert_eq!(pos_fs.y + HEIGHT.ceil() as i32, 1080);
}

#[test]
fn mascot_sfx_triggers_appear_sign_raise_and_retract_once_in_order() {
    let exit_ms = 7320;
    let mut normal = sfx::CueTracker::new(0, exit_ms, true, false);
    let mut cues = Vec::new();
    for ms in [0, 100, 300, 440, 500, 1320, 4000, exit_ms, exit_ms + 200] {
        if let Some(c) = normal.update(ms) {
            cues.push(c);
        }
    }
    assert_eq!(
        cues,
        vec![
            sfx::SfxCue::CatAppear,
            sfx::SfxCue::SignRaise,
            sfx::SfxCue::CatRetract
        ]
    );
    // Manual retract after natural exit must not double-play
    assert_eq!(normal.trigger_retract(), None);

    // Urgent alerts also emit CatAppear -> SignRaise -> CatRetract
    let mut urgent = sfx::CueTracker::new(0, 6000, true, true);
    let mut urgent_cues = Vec::new();
    for ms in [0, 120, 270, 500, 6000] {
        if let Some(c) = urgent.update(ms) {
            urgent_cues.push(c);
        }
    }
    assert_eq!(
        urgent_cues,
        vec![
            sfx::SfxCue::CatAppear,
            sfx::SfxCue::SignRaise,
            sfx::SfxCue::CatRetract
        ]
    );

    // Recreating a Sign mid-flight (e.g., DPI/theme change) never replays past cues
    let mut resumed = sfx::CueTracker::new(1500, exit_ms, true, false);
    assert_eq!(resumed.update(1500), None);
    assert_eq!(resumed.update(3000), None);
    assert_eq!(resumed.trigger_retract(), Some(sfx::SfxCue::CatRetract));
    assert_eq!(resumed.trigger_retract(), None);
}

fn pcm_samples(wav: &[u8]) -> Vec<i16> {
    wav[44..]
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect()
}

fn pcm_rms(samples: &[i16]) -> f64 {
    (samples.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
}

#[test]
fn synthesized_mascot_wav_buffers_are_valid_non_clipping_and_click_free() {
    for cue in [
        sfx::SfxCue::CatAppear,
        sfx::SfxCue::SignRaise,
        sfx::SfxCue::CatRetract,
    ] {
        let wav = sfx::wav_bytes(cue);
        assert!(wav.len() > 44 + 4000, "{cue:?} WAV unexpectedly short");
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        let riff_size = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
        let data_size = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(riff_size, wav.len() - 8);
        assert_eq!(data_size, wav.len() - 44);
        assert_eq!(data_size % 2, 0);

        let samples = pcm_samples(wav);
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        let rms = pcm_rms(&samples);
        // Audible energy, zero hard clipping, and click-free fade endpoints
        assert!(rms > 600.0, "{cue:?} RMS too quiet: {rms}");
        assert!(peak < 31_500, "{cue:?} peak too close to clipping: {peak}");
        assert!(
            samples[0].abs() <= 16,
            "{cue:?} start sample pop: {}",
            samples[0]
        );
        assert!(
            samples[samples.len() - 1].abs() <= 16,
            "{cue:?} end sample pop: {}",
            samples[samples.len() - 1]
        );
    }
}

#[test]
fn mascot_foley_keeps_a_soft_attack_and_an_audible_body() {
    // Measured RMS of the previous PCM16 cues. Leave 6–12 dB of attenuation
    // so a future mix cannot restore the loud chirp or silence the warning.
    for (cue, previous_rms, duration_ms) in [
        (sfx::SfxCue::CatAppear, 9268.0, 245),
        (sfx::SfxCue::SignRaise, 4456.0, 205),
        (sfx::SfxCue::CatRetract, 5506.0, 240),
    ] {
        let samples = pcm_samples(sfx::wav_bytes(cue));
        let rate = sfx::SAMPLE_RATE as usize;
        assert_eq!(samples.len(), rate * duration_ms / 1000, "{cue:?}");
        let rms = pcm_rms(&samples);
        assert!(
            (0.25..=0.50).contains(&(rms / previous_rms)),
            "{cue:?} RMS: {rms}"
        );
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(peak <= 8192, "{cue:?} needs 12 dB of headroom: {peak}");

        // Check whole 10 ms windows: a zero first/last sample can still hide a pop.
        let edge = rate / 100;
        assert!(pcm_rms(&samples[..edge]) < rms / 4.0, "{cue:?} attack");
        assert!(
            pcm_rms(&samples[samples.len() - edge..]) < rms / 8.0,
            "{cue:?} release"
        );

        // Differences emphasize treble even if a bright cue is turned down.
        // Allow the slope of a 600 Hz sine on average. Individual steps
        // can be as steep as the 460 Hz voice's second harmonic.
        let sine_step = |hz: f64| 2.0 * (std::f64::consts::PI * hz / rate as f64).sin();
        let mut step_energy = 0.0;
        let mut max_step = 0_u16;
        for pair in samples.windows(2) {
            let step = pair[0].abs_diff(pair[1]);
            max_step = max_step.max(step);
            step_energy += f64::from(step).powi(2);
        }
        let step_rms = (step_energy / (samples.len() - 1) as f64).sqrt();
        assert!(step_rms < rms * sine_step(600.0), "{cue:?} too bright");
        assert!(
            f64::from(max_step) < f64::from(peak) * sine_step(920.0),
            "{cue:?} abrupt PCM step: {max_step}"
        );
    }
}

#[test]
fn missing_hud_routes_the_original_id_to_windows() {
    Notifications::default().send(&sample("tier-jump", false).alert, "eco");
    assert!(FALLBACK.lock().unwrap().iter().any(|id| id == "tier-jump"));
}

static FRAMES: AtomicUsize = AtomicUsize::new(0);
static RECORD: AtomicBool = AtomicBool::new(false);
static TOOK_FOCUS: AtomicBool = AtomicBool::new(false);

fn output() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("wattpulse-sign-{}", std::process::id()))
}

unsafe fn save(surface: &Surface, name: &str) {
    let _ = GdiFlush();
    let bytes =
        std::slice::from_raw_parts(surface.bits, (surface.width * surface.height * 4) as usize);
    std::fs::write(
        output().join(format!("{name}-{}x{}.bgra", surface.width, surface.height)),
        bytes,
    )
    .unwrap();
}

pub(super) unsafe fn record_frame(sign: &Sign, ms: u64, alpha: f32) {
    FRAMES.fetch_add(1, Ordering::Relaxed);
    if GetForegroundWindow() == sign.hwnd {
        TOOK_FOCUS.store(true, Ordering::Relaxed);
    }
    if RECORD.load(Ordering::Relaxed) {
        save(
            &sign.surface,
            &format!("frame-{ms:05}-{:03}", (alpha * 255.0).round() as u8),
        );
    }
}

#[test]
#[ignore = "writes GDI+ motion and DPI samples to a temporary directory"]
fn capture_sign_poses() {
    std::fs::create_dir_all(output()).unwrap();
    println!("{}", output().display());
    unsafe {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        assert_eq!(GdiplusStartup(&mut token, &input, null_mut()), GdipOk);
        let mut long = sample("month100", true);
        let message = &mut Arc::get_mut(&mut long).unwrap().alert;
        message.title = "Đã chạm hạn mức điện tháng".into();
        message.body = "Tháng này · 1.234.567.890 ₫ / 1.200.000.000 ₫".into();
        let mut month80 = sample("month80", false);
        let m80 = &mut Arc::get_mut(&mut month80).unwrap().alert;
        m80.title = "Đã dùng 80% hạn mức tháng".into();
        m80.body = "Tháng này · 240.000 ₫ / 300.000 ₫".into();
        let mut balanced = sample("test-alert", false);
        Arc::get_mut(&mut balanced).unwrap().mode = "balanced".into();
        for (tag, item, light, scale) in [
            ("long150", long.clone(), true, 1.5),
            ("long100", long, false, 1.0),
            ("month80_100", month80, true, 1.0),
            ("critical", sample("daily100", true), false, 2.0),
            ("warning", sample("daily80", false), true, 1.5),
            ("normal100", balanced.clone(), false, 1.0),
            ("normal150", balanced, false, 1.5),
        ] {
            let surface = Surface::new(
                (WIDTH * scale).ceil() as i32,
                (HEIGHT * scale).ceil() as i32,
            )
            .unwrap();
            for ms in [
                0, 120, 220, 340, 460, 580, 700, 810, 960, 1140, 1320, 2220, 4020, 7560,
            ] {
                let p = Pose::at(ms, 7320, true, item.critical()).unwrap();
                assert!(art::paint(&surface, scale, &item, light, None, p));
                save(&surface, &format!("{tag}-{ms}"));
            }
        }
        GdiplusShutdown(token);
    }
}

unsafe fn sample_process(tag: &str, started: Instant) {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetGuiResources, GetProcessTimes, GR_GDIOBJECTS,
    };
    let process = GetCurrentProcess();
    let mut mem = PROCESS_MEMORY_COUNTERS_EX::default();
    let len = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    GetProcessMemoryInfo(
        process,
        (&mut mem as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
        len,
    )
    .unwrap();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    GetProcessTimes(
        process,
        &mut FILETIME::default(),
        &mut FILETIME::default(),
        &mut kernel,
        &mut user,
    )
    .unwrap();
    let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    println!(
        "{tag} t={:?} cpu_us={} private_KiB={} ws_KiB={} GDI={} frames={}",
        started.elapsed(),
        (ticks(kernel) + ticks(user)) / 10,
        mem.PrivateUsage / 1024,
        mem.WorkingSetSize / 1024,
        GetGuiResources(process, GR_GDIOBJECTS),
        FRAMES.load(Ordering::Relaxed)
    );
}

// Invokes the dashboard command on a mock Tauri runtime and real native message pump.
// No app startup, sensor/automation tick, hotkey, URI registration or power action.
#[test]
#[ignore = "interactive Windows desktop only, displays test signs without taking focus"]
fn native_notification_dry_run() {
    // MockRuntime doesn't do Tao's per-monitor DPI initialization. Match the desktop runtime.
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    use crate::{
        AppCore, EnergyStore, HudSceneTracker, PowerAutomationEngine, SharedState,
        WindowsSystemController,
    };
    use std::sync::mpsc;
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
    let out = output();
    std::fs::create_dir_all(&out).unwrap();
    println!("{}", out.display());
    let mut store = EnergyStore::open(&out.join("data")).unwrap();
    store.settings_mut().budget.notify_enabled = true;
    store.settings_mut().power_automation.idle_policy.dry_run = true;
    store.settings_mut().power_automation.active_mode = "balanced".into();
    let controller = WindowsSystemController::default();
    let notices = controller.notices.clone();
    let core = Arc::new(Mutex::new(AppCore {
        store,
        automation: PowerAutomationEngine::new(Box::new(controller)),
        hud_scene: HudSceneTracker::new(),
        last_gpu_encode_pct: 0.0,
        latest_raw_tick: None,
        latest_snapshot: None,
        latest_smart_plug: None,
    }));
    let (tx, rx) = mpsc::channel();
    let hud = Arc::new(NativeHudHandle::spawn(
        HudRenderData {
            visible: false,
            ..Default::default()
        },
        notices.clone(),
        move |event| {
            let _ = tx.send(event);
        },
    ));
    let idle_countdown_gate = core.lock().unwrap().automation.idle_countdown_handle();
    let state = SharedState {
        core,
        hud: hud.clone(),
        quitting: Default::default(),
        dashboard_open: Default::default(),
        idle_countdown_gate,
        sleep_shutdown_cancel: Default::default(),
    };
    let app = mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![crate::send_test_notification])
        .build(mock_context(noop_assets()))
        .unwrap();
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let send = || {
        let reply = get_ipc_response(
            &webview,
            tauri::webview::InvokeRequest {
                cmd: "send_test_notification".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: "http://tauri.localhost".parse().unwrap(),
                body: Default::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .unwrap()
        .deserialize::<serde_json::Value>()
        .unwrap();
        assert_eq!(reply["ok"], true);
    };
    let sleep = |ms| thread::sleep(Duration::from_millis(ms));
    unsafe {
        let window = || {
            let w = FindWindowW(CLASS, PCWSTR::null()).ok()?;
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            (pid == std::process::id() && IsWindowVisible(w).as_bool()).then_some(w)
        };
        sleep(450);
        assert_ne!(notices.0.lock().unwrap().hud, 0);
        let pos =
            placement().expect("Shell must accept notifications and foreground must be windowed");
        println!(
            "placement={pos:?} animation={}",
            client_animations_enabled()
        );
        let start = Instant::now();
        sample_process("idle", start);
        sleep(1600);
        sample_process("before", start);
        let fg = GetForegroundWindow();
        RECORD.store(
            std::env::var_os("WATTPULSE_CAPTURE_SIGN").is_some(),
            Ordering::Relaxed,
        );
        send();
        sleep(1750);
        sample_process("enter", start);
        let w = window().expect("expected layered sign");
        let foreground = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        println!(
            "foreground unchanged={} owned_by_test={}",
            foreground == fg,
            pid == std::process::id()
        );
        // The user can switch between other applications during the run.
        assert_ne!(pid, std::process::id());
        assert_ne!(foreground, w);
        let mut bounds = RECT::default();
        GetWindowRect(w, &mut bounds).unwrap();
        assert_eq!((bounds.left, bounds.top), (pos.x, pos.y));
        let monitor = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
        assert_eq!(
            (bounds.right, bounds.bottom),
            (info.rcWork.right, info.rcWork.bottom)
        );
        let style = GetWindowLongW(w, GWL_EXSTYLE) as u32;
        assert_eq!(style & WS_EX_TRANSPARENT.0, 0);
        for flag in [
            WS_EX_LAYERED,
            WS_EX_TOOLWINDOW,
            WS_EX_NOACTIVATE,
            WS_EX_TOPMOST,
        ] {
            assert_ne!(style & flag.0, 0);
        }
        sleep(1700);
        sample_process("hold", start);
        let frames = FRAMES.load(Ordering::Relaxed);
        sleep(1700);
        let delta = FRAMES.load(Ordering::Relaxed) - frames;
        if client_animations_enabled() {
            assert!((1..=45).contains(&delta));
        } else {
            assert_eq!(delta, 0);
        }
        sample_process("reading", start);
        let mut seconds = 0u32;
        system_parameter(SPI_GETMESSAGEDURATION, 0, &mut seconds);
        sleep(seconds.max(6) as u64 * 1000 - 2550);
        sample_process("gone", start);
        assert!(window().is_none());
        RECORD.store(false, Ordering::Relaxed);
        let frames = FRAMES.load(Ordering::Relaxed);
        sleep(1500);
        sample_process("idle_again", start);
        assert_eq!(frames, FRAMES.load(Ordering::Relaxed));
        // Send messages only to our test PID, never synthesize desktop input.
        let rest_pose = Pose::at(art::ENTER, 7320, false, false).unwrap();
        for action in [Action::Close, Action::Open, Action::Dismiss] {
            let (x, y) = rest_pose.action_center(action);
            send();
            sleep(1710);
            let w = window().unwrap();
            let lp = LPARAM(((y * pos.scale) as isize) << 16 | (x * pos.scale) as isize);
            for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                PostMessageW(w, msg, WPARAM(0), lp).unwrap();
            }
            sleep(130);
            assert!(window().is_none());
            match action {
                Action::Close => assert!(rx.try_recv().is_err()),
                Action::Open => assert!(matches!(rx.try_recv(), Ok(HudEvent::OpenDashboard))),
                Action::Dismiss => assert!(
                    matches!(rx.try_recv(), Ok(HudEvent::DismissAlert(id)) if id == "test-alert")
                ),
            }
        }
        sample_process("after_clicks", start);
        // Simulate a fullscreen transition while a real HWND is visible.
        // Only the placement decision is injected. The desktop stays unchanged.
        let queue = Notifications::default();
        let item = sample("daily80", false);
        queue.0.lock().unwrap().enqueue(item.clone());
        let mut presenter = Presenter {
            notices: queue.clone(),
            sign: None,
            failed: None,
        };
        let data = Mutex::new(HudRenderData::default());
        presenter.present(item.clone(), Ok(pos), &data);
        assert!(window().is_some());
        presenter.present(item.clone(), Err(Blocked::Quiet), &data);
        assert!(window().is_none());
        assert!(Arc::ptr_eq(&item, &queue.current().unwrap()));
        presenter.present(item, Ok(pos), &data);
        assert!(window().is_some());
        drop(presenter);
        assert!(window().is_none());
        assert!(!TOOK_FOCUS.load(Ordering::Relaxed));
        hud.shutdown();
        assert!(FALLBACK.lock().unwrap().is_empty());
    }
}
