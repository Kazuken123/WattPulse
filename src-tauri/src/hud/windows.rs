//! Native Win32 + GDI+ Layered Floating HUD (`UpdateLayeredWindow`).
//! Runs on its own dedicated native Win32 thread with ZERO WebView2 / Chromium overhead!
//!
//! Features:
//! - Context-adaptive UI layouts tailored to Standard, Game Mode, Render/Heavy, and Cinema Video.
//! - Auto-Boost & mode-switch notifications (click-through
//!   stays enabled during notifications so mouse clicks always pass cleanly into games).
//! - Animated transitions (height morph, accent color cross-fade, subtle slide)
//!   that automatically stop the animation timer when settled.
//! - A separate, low-frequency pixel mascot updates only its region of the cached HUD.
//! - Preserves 100% of WattPulse HUD UX invariants:
//!   - Always-on-top (`HWND_TOPMOST`, `SWP_NOACTIVATE`) over fullscreen borderless games.
//!   - Click-through by default (`WS_EX_TRANSPARENT`).
//!   - Dimmed transparent when idle (`hudIdleOpacity`), NEVER brightens on hover.
//!   - `Alt + Click #1` wakes HUD for drag & scroll-wheel width resize (`340..540 DIP`).
//!   - `Click #2` while awake opens the React Dashboard.
//!   - `WM_CLOSE` guard ignores external close; exits only on explicit `WM_HUD_QUIT`.
//!   - Global hotkey `Ctrl+Shift+W` toggles HUD visibility anytime.

use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

mod mascot;
mod notice;
mod temperature;
pub use notice::Notifications;

use super::scene::{
    banner_envelope, ease_out_cubic, lerp_argb, lerp_f32, thermal_color_argb, with_alpha,
    HudBannerNotice, HudSceneKind,
};
use super::{HudEvent, HudRenderData};
use crate::types::{CpuTempSource, GpuTempSource, GpuUtilSource};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetDeviceCaps, ReleaseDC,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, GdiFlush, HBITMAP, HDC, HGDIOBJ, LOGPIXELSX,
};
use windows::Win32::Graphics::GdiPlus::{
    CombineModeIntersect, CombineModeReplace, FillModeAlternate, FontStyleBold, FontStyleRegular,
    GdipAddPathPolygon, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreateFromHDC,
    GdipCreatePath, GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeleteStringFormat,
    GdipDrawString, GdipFillPath, GdipFillRectangles, GdipGraphicsClear,
    GdipMeasureString, GdipResetClip, GdipRestoreGraphics, GdipSaveGraphics,
    GdipScaleWorldTransform, GdipSetClipPath, GdipSetSmoothingMode,
    GdipSetStringFormatAlign, GdipSetStringFormatFlags,
    GdipSetStringFormatLineAlign, GdipSetStringFormatTrimming, GdipSetTextRenderingHint,
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpBrush, GpFont, GpFontFamily,
    GpGraphics, GpPath, GpSolidFill, GpStringFormat, MatrixOrderPrepend, Ok as GdipOk,
    PointF, RectF, SmoothingModeNone, StringAlignmentCenter, StringAlignmentFar, StringAlignmentNear,
    StringFormatFlagsNoWrap, StringTrimmingEllipsisCharacter, TextRenderingHintAntiAliasGridFit,
    UnitPixel,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_CONTROL,
    MOD_SHIFT, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongW, GetWindowRect, KillTimer, LoadCursorW, PostMessageW, RegisterClassExW,
    SetCursor, SetTimer, SetWindowLongW, SetWindowPos, ShowWindow, TranslateMessage,
    UpdateLayeredWindow, UpdateLayeredWindowIndirect, UPDATELAYEREDWINDOWINFO,
    CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    IDC_SIZEALL, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_CLOSE, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SETCURSOR, WM_TIMER, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WM_SETTINGCHANGE,
};

const WM_HUD_UPDATE: u32 = WM_APP + 10;
const WM_HUD_SNAP: u32 = WM_APP + 11;
const WM_HUD_WAKE: u32 = WM_APP + 12;
const WM_HUD_QUIT: u32 = WM_APP + 13;

const TIMER_ALT_POLL: usize = 1;
const TIMER_SLEEP: usize = 2;
const TIMER_TOPMOST: usize = 3;
const TIMER_ANIM: usize = 4;
const TIMER_MASCOT: usize = 5;
const HOTKEY_TOGGLE_HUD: i32 = 0x5750; // "WP"

const BANNER_FULL_H_DIP: f32 = 56.0;
const SCENE_TRANSITION_MS: f32 = 420.0;

pub struct NativeHudHandle {
    hwnd: Arc<Mutex<isize>>,
    shared: Arc<Mutex<HudRenderData>>,
}

impl NativeHudHandle {
    pub fn spawn<F>(initial: HudRenderData, notices: Notifications, on_event: F) -> Self
    where
        F: Fn(HudEvent) + Send + Sync + 'static,
    {
        let shared = Arc::new(Mutex::new(initial));
        let hwnd_arc = Arc::new(Mutex::new(0isize));

        let shared_t = shared.clone();
        let hwnd_t = hwnd_arc.clone();
        let cb: Arc<dyn Fn(HudEvent) + Send + Sync> = Arc::new(on_event);

        thread::spawn(move || {
            run_hud_thread(shared_t, hwnd_t, notices, cb);
        });

        Self {
            hwnd: hwnd_arc,
            shared,
        }
    }

    pub fn attach_app(&self, _app: tauri::AppHandle) {}

    pub fn update(&self, data: HudRenderData) {
        if let Ok(mut guard) = self.shared.lock() {
            *guard = data;
        }
        self.post(WM_HUD_UPDATE, 0, 0);
    }

    pub fn snap_top_right(&self) {
        self.post(WM_HUD_SNAP, 0, 0);
    }

    pub fn set_awake(&self, awake: bool) {
        self.post(WM_HUD_WAKE, if awake { 1 } else { 0 }, 0);
    }

    pub fn start_drag(&self) {}

    pub fn finish_drag(&self) -> Option<(i32, i32)> {
        None
    }

    pub fn shutdown(&self) {
        self.post(WM_HUD_QUIT, 0, 0);
    }

    fn post(&self, msg: u32, wp: usize, lp: isize) {
        if let Ok(guard) = self.hwnd.lock() {
            let raw = *guard;
            if raw != 0 {
                unsafe {
                    let _ = PostMessageW(HWND(raw as *mut _), msg, WPARAM(wp), LPARAM(lp));
                }
            }
        }
    }
}

struct HudWndState {
    shared: Arc<Mutex<HudRenderData>>,
    on_event: Arc<dyn Fn(HudEvent) + Send + Sync>,
    awake: bool,
    dragging: bool,
    drag_moved: bool,
    was_awake_at_down: bool,
    drag_start_cursor: POINT,
    drag_start_win: POINT,
    alt_down: bool,
    polling: bool,
    x: i32, // physical screen pixels
    y: i32,
    w_dip: i32, // logical DIPs (340..540)
    h_dip: i32, // current rendered height in DIPs
    scale: f32,
    expand_btn_rect: RECT, // logical DIPs
    open_btn_rect: RECT,
    surface: Option<Surface>,
    mascot: mascot::Clock,
    mascot_timer_running: bool,
    client_animations: bool,

    // 60 FPS smooth transition & Dynamic Island state (timer auto-stops when settled)
    anim_timer_ms: u32,
    last_anim_tick: Instant,
    cur_height_dip: f32,
    cur_opacity: f32,
    cur_accent: u32,
    last_scene: HudSceneKind,
    scene_transition_started: Option<Instant>,
    last_banner_seq: u64,
    active_banner: Option<HudBannerNotice>,
    banner_started: Option<Instant>,
}

static HUD_STATE_PTR: Mutex<usize> = Mutex::new(0);

fn client_animations_enabled() -> bool {
    let mut enabled = BOOL(0);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        ).is_ok() && enabled.as_bool()
    }
}

fn query_dpi_scale() -> f32 {
    unsafe {
        let hdc = GetDC(HWND::default());
        let dpi = if !hdc.is_invalid() {
            let d = GetDeviceCaps(hdc, LOGPIXELSX);
            let _ = ReleaseDC(HWND::default(), hdc);
            d
        } else {
            96
        };
        (dpi as f32 / 96.0).clamp(1.0, 3.0)
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn default_top_right_px(w_px: i32, scale: f32) -> (i32, i32) {
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let pad = (14.0 * scale).round() as i32;
        ((sw - w_px - pad).max(8), pad)
    }
}

fn clamp_pos_px(x: i32, y: i32, w_px: i32, h_px: i32) -> (i32, i32) {
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        (x.clamp(-w_px + 80, sw - 80), y.clamp(0, sh - h_px.min(80)))
    }
}

impl HudWndState {
    fn new(
        shared: Arc<Mutex<HudRenderData>>,
        on_event: Arc<dyn Fn(HudEvent) + Send + Sync>,
        init: &HudRenderData,
        scale: f32,
        x: i32,
        y: i32,
    ) -> Self {
        let now = Instant::now();
        let h_dip = init.scene.base_height_dip(init.expanded);
        Self {
            shared,
            on_event,
            awake: false,
            dragging: false,
            drag_moved: false,
            was_awake_at_down: false,
            drag_start_cursor: POINT { x: 0, y: 0 },
            drag_start_win: POINT { x, y },
            alt_down: false,
            polling: false,
            x,
            y,
            w_dip: init.width.clamp(340, 540),
            h_dip,
            scale,
            expand_btn_rect: RECT::default(),
            open_btn_rect: RECT::default(),
            surface: None,
            mascot: mascot::Clock::new(now),
            mascot_timer_running: false,
            client_animations: client_animations_enabled(),
            anim_timer_ms: 0,
            last_anim_tick: now,
            cur_height_dip: h_dip as f32,
            cur_opacity: init.idle_opacity.clamp(0.15, 0.75) as f32,
            cur_accent: init.mascot.accent(init.light_theme),
            last_scene: init.scene,
            scene_transition_started: None,
            last_banner_seq: init.banner.as_ref().map(|b| b.seq).unwrap_or(0),
            active_banner: None,
            banner_started: None,
        }
    }

    // The low-frequency sprite clock is independent of banner/preview duration
    // and of the full-window transition timer. Sensor ticks preserve its phase.
    fn mascot_interval_ms(&self, data: &HudRenderData) -> u64 {
        if data.visible && self.client_animations { data.mascot.frame_ms() } else { 0 }
    }

    unsafe fn sync_mascot(&mut self, hwnd: HWND, data: &HudRenderData, now: Instant) {
        let frame_ms = self.mascot_interval_ms(data);
        let changed = self.mascot.set(data.mascot.row(), frame_ms, now);
        if self.mascot_timer_running && (changed || frame_ms == 0) {
            let _ = KillTimer(hwnd, TIMER_MASCOT);
            self.mascot_timer_running = false;
        }
        if frame_ms != 0 && !self.mascot_timer_running {
            self.mascot_timer_running = SetTimer(hwnd, TIMER_MASCOT, frame_ms as u32, None) != 0;
        }
    }

    fn banner_metrics(&self, now: Instant) -> Option<(f32, f32, f32)> {
        let banner = self.active_banner.as_ref()?;
        let started = self.banner_started?;
        let elapsed_ms = now.saturating_duration_since(started).as_millis() as u32;
        if elapsed_ms >= banner.duration_ms {
            return None;
        }
        if !self.client_animations {
            return Some((1.0, 1.0, 1.0));
        }
        let (hf, alpha, rem, _) = banner_envelope(elapsed_ms, banner.duration_ms);
        Some((hf, alpha, rem))
    }

    fn target_opacity(&self, data: &HudRenderData, banner_live: bool) -> f32 {
        if self.awake || self.dragging {
            data.active_opacity.clamp(0.75, 1.0) as f32
        } else if banner_live {
            (data.active_opacity.max(0.94)).clamp(0.82, 1.0) as f32
        } else {
            data.idle_opacity.clamp(0.15, 0.75) as f32
        }
    }

    fn target_height_dip(&self, data: &HudRenderData, now: Instant) -> f32 {
        let base = data.scene.base_height_dip(data.expanded) as f32;
        let extra = self
            .banner_metrics(now)
            .map(|(hf, _, _)| (BANNER_FULL_H_DIP * hf).max(0.0))
            .unwrap_or(0.0);
        base + extra
    }

    // Only the entry, exit and live transitions need full-speed GDI painting.
    // A stationary banner changes on the 24 countdown boundaries. The sprite
    // has a separate timer and restores just its own rectangle between them.
    fn next_paint_ms(&self, data: &HudRenderData, now: Instant) -> u32 {
        if !data.visible { return 0; }
        let mut wait = 0;
        if let (Some(b), Some(start)) = (&self.active_banner, self.banner_started) {
            let elapsed = now.saturating_duration_since(start).as_millis() as u32;
            let left = b.duration_ms.saturating_sub(elapsed);
            if !self.client_animations { return left.max(1); }
            if elapsed < 360 || left <= 380 { return 16; }
            let cell = elapsed * 24 / b.duration_ms;
            let boundary = ((cell + 1) * b.duration_ms).div_ceil(24);
            wait = (boundary - elapsed).min(left - 380).max(10);
        }
        if self.scene_transition_started.is_some()
            || (self.cur_height_dip - self.target_height_dip(data, now)).abs() > 0.35
            || (self.cur_opacity - self.target_opacity(data, wait != 0)).abs() > 0.006
            || self.cur_accent != data.mascot.accent(data.light_theme)
        {
            return 16;
        }
        wait
    }

    fn sync_from_data(&mut self, data: &HudRenderData, now: Instant) {
        if let Some(ref b) = data.banner {
            if b.seq > self.last_banner_seq {
                self.last_banner_seq = b.seq;
                self.active_banner = Some(b.clone());
                self.banner_started = Some(now);
            }
        }
        if data.scene != self.last_scene {
            self.last_scene = data.scene;
            self.scene_transition_started = Some(now);
        }
    }

    fn step_animations(&mut self, data: &HudRenderData, now: Instant) {
        let dt = now
            .saturating_duration_since(self.last_anim_tick)
            .as_secs_f32()
            .clamp(0.004, 0.06);
        self.last_anim_tick = now;

        // Expire finished banner cleanly
        if let (Some(ref b), Some(started)) = (&self.active_banner, self.banner_started) {
            if now.saturating_duration_since(started).as_millis() as u32 >= b.duration_ms {
                self.active_banner = None;
                self.banner_started = None;
            }
        }
        if let Some(started) = self.scene_transition_started {
            if (now.saturating_duration_since(started).as_millis() as f32) >= SCENE_TRANSITION_MS {
                self.scene_transition_started = None;
            }
        }

        let banner_live = self.banner_metrics(now).is_some();
        let target_h = self.target_height_dip(data, now);
        let accent = data.mascot.accent(data.light_theme);
        if !self.client_animations {
            self.scene_transition_started = None;
            self.cur_height_dip = target_h;
            self.h_dip = target_h.round().max(96.0) as i32;
            self.cur_opacity = self.target_opacity(data, banner_live);
            self.cur_accent = accent;
            return;
        }
        let h_alpha = 1.0 - (-dt * 18.0).exp();
        if (self.cur_height_dip - target_h).abs() <= 0.35 {
            self.cur_height_dip = target_h;
        } else {
            self.cur_height_dip = lerp_f32(self.cur_height_dip, target_h, h_alpha);
        }
        self.h_dip = self.cur_height_dip.round().max(96.0) as i32;

        let target_op = self.target_opacity(data, banner_live);
        let op_alpha = 1.0 - (-dt * 12.0).exp();
        if (self.cur_opacity - target_op).abs() <= 0.006 {
            self.cur_opacity = target_op;
        } else {
            self.cur_opacity = lerp_f32(self.cur_opacity, target_op, op_alpha);
        }

        // At least 1/5 so rounding cannot strand a channel 3 units away.
        let col_alpha = (1.0 - (-dt * 14.0).exp()).clamp(0.2, 1.0);
        self.cur_accent = if color_close(self.cur_accent, accent) {
            accent
        } else {
            lerp_argb(self.cur_accent, accent, col_alpha)
        };
    }
}

fn color_close(a: u32, b: u32) -> bool {
    let d = |shift: u32| -> i32 { (((a >> shift) & 0xFF) as i32 - ((b >> shift) & 0xFF) as i32).abs() };
    d(24) <= 2 && d(16) <= 2 && d(8) <= 2 && d(0) <= 2
}

unsafe fn sync_anim_timer(hwnd: HWND, st: &mut HudWndState, data: &HudRenderData) {
    let now = Instant::now();
    let interval = st.next_paint_ms(data, now);
    if interval == st.anim_timer_ms { return; }
    if interval == 0 {
        let _ = KillTimer(hwnd, TIMER_ANIM);
        st.anim_timer_ms = 0;
    } else {
        if st.anim_timer_ms == 0 { st.last_anim_tick = now; }
        st.anim_timer_ms = if SetTimer(hwnd, TIMER_ANIM, interval, None) != 0 { interval } else { 0 };
    }
}

fn run_hud_thread(
    shared: Arc<Mutex<HudRenderData>>,
    hwnd_out: Arc<Mutex<isize>>,
    notices: Notifications,
    on_event: Arc<dyn Fn(HudEvent) + Send + Sync>,
) {
    unsafe {
        let mut gdip_token = 0usize;
        let startup_in = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: windows::Win32::Foundation::BOOL(0),
            SuppressExternalCodecs: windows::Win32::Foundation::BOOL(0),
        };
        let _ = GdiplusStartup(&mut gdip_token, &startup_in, null_mut());

        let hinstance: HINSTANCE = GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into();
        let class_name = to_wide("WattPulseNativeHudClass");

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(hud_wnd_proc),
            hInstance: hinstance,
            hCursor: LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..zeroed()
        };
        RegisterClassExW(&wc);

        let init = shared.lock().map(|g| g.clone()).unwrap_or_default();
        let scale = query_dpi_scale();
        let w_dip = init.width.clamp(340, 540);
        let h_dip = init.scene.base_height_dip(init.expanded);
        let w_px = (w_dip as f32 * scale).round() as i32;
        let h_px = (h_dip as f32 * scale).round() as i32;
        let (x, y) = init
            .saved_pos
            .map(|(dx, dy)| ((dx as f32 * scale).round() as i32, (dy as f32 * scale).round() as i32))
            .unwrap_or_else(|| default_top_right_px(w_px, scale));
        let (x, y) = clamp_pos_px(x, y, w_px, h_px);

        let state = Box::new(HudWndState::new(shared.clone(), on_event.clone(), &init, scale, x, y));
        let state_ptr = Box::into_raw(state);
        if let Ok(mut sp) = HUD_STATE_PTR.lock() {
            *sp = state_ptr as usize;
        }

        let ex_style = WS_EX_LAYERED
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | if init.click_through {
                WS_EX_TRANSPARENT
            } else {
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0)
            };

        let title = to_wide("WattPulse HUD");
        let Ok(hwnd) = CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            x,
            y,
            w_px,
            h_px,
            HWND::default(),
            None,
            hinstance,
            None,
        ) else {
            let _ = Box::from_raw(state_ptr);
            GdiplusShutdown(gdip_token);
            return;
        };

        if let Ok(mut out) = hwnd_out.lock() {
            *out = hwnd.0 as isize;
        }

        if !cfg!(test) {
            let _ = RegisterHotKey(hwnd, HOTKEY_TOGGLE_HUD, MOD_CONTROL | MOD_SHIFT, b'W' as u32);
        }
        sync_visibility_timers(hwnd, &mut *state_ptr, init.visible);

        if init.visible {
            apply_click_through(hwnd, &*state_ptr, &init);
            render_hud(hwnd, &mut *state_ptr);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        // The same pump serves the independent sign, even when the HUD is hidden.
        let mut presenter = notice::Presenter::new(hwnd, notices);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).0 > 0 {
            if presenter.handle(&msg, &shared, &*on_event) {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(presenter);

        if !cfg!(test) {
            let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_HUD);
        }
        if let Ok(mut out) = hwnd_out.lock() {
            *out = 0;
        }
        if let Ok(mut sp) = HUD_STATE_PTR.lock() {
            *sp = 0;
        }
        let _ = Box::from_raw(state_ptr);
        GdiplusShutdown(gdip_token);
    }
}

unsafe fn get_state() -> Option<&'static mut HudWndState> {
    let raw = HUD_STATE_PTR.lock().ok().map(|g| *g).unwrap_or(0);
    if raw == 0 {
        None
    } else {
        Some(&mut *(raw as *mut HudWndState))
    }
}

// The registered hotkey receives messages without polling. Hidden windows
// have no hit target and don't need their z-order maintained.
unsafe fn sync_visibility_timers(hwnd: HWND, st: &mut HudWndState, visible: bool) {
    if visible == st.polling { return; }
    st.polling = visible;
    if visible {
        st.alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
        SetTimer(hwnd, TIMER_ALT_POLL, 60, None);
        SetTimer(hwnd, TIMER_TOPMOST, 3000, None);
    } else {
        let _ = KillTimer(hwnd, TIMER_ALT_POLL);
        let _ = KillTimer(hwnd, TIMER_TOPMOST);
        let _ = KillTimer(hwnd, TIMER_SLEEP);
        st.awake = false;
        st.alt_down = false;
    }
}

unsafe fn apply_click_through(hwnd: HWND, st: &HudWndState, data: &HudRenderData) {
    // Banner display intentionally does NOT disable click-through so games never lose mouse focus!
    let want_transparent = data.click_through && !st.awake && !st.dragging && !st.alt_down;
    let cur = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let has_trans = (cur & WS_EX_TRANSPARENT.0) != 0;
    if want_transparent != has_trans {
        let next = if want_transparent {
            cur | WS_EX_TRANSPARENT.0
        } else {
            cur & !WS_EX_TRANSPARENT.0
        };
        SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

unsafe fn wake_hud(hwnd: HWND, st: &mut HudWndState, duration_ms: u32) {
    st.awake = true;
    SetTimer(hwnd, TIMER_SLEEP, duration_ms, None);
    let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
    apply_click_through(hwnd, st, &data);
    render_hud(hwnd, st);
    sync_anim_timer(hwnd, st, &data);
}

unsafe extern "system" fn hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(st) = get_state() else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };

    match msg {
        WM_HUD_UPDATE => {
            let now = Instant::now();
            let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
            st.sync_from_data(&data, now);
            sync_visibility_timers(hwnd, st, data.visible);

            let new_w_dip = data.width.clamp(340, 540);
            if new_w_dip != st.w_dip {
                let old_w_px = (st.w_dip as f32 * st.scale).round() as i32;
                let new_w_px = (new_w_dip as f32 * st.scale).round() as i32;
                let cur_h_px = (st.h_dip as f32 * st.scale).round() as i32;
                let right_edge = st.x + old_w_px;
                st.w_dip = new_w_dip;
                if data.saved_pos.is_none() {
                    let (dx, dy) = default_top_right_px(new_w_px, st.scale);
                    st.x = dx;
                    st.y = dy;
                } else {
                    let (cx, cy) = clamp_pos_px(right_edge - new_w_px, st.y, new_w_px, cur_h_px);
                    st.x = cx;
                    st.y = cy;
                }
            }

            apply_click_through(hwnd, st, &data);
            if data.visible {
                if st.anim_timer_ms != 16 || !st.client_animations {
                    st.step_animations(&data, now);
                }
                render_hud(hwnd, st);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                sync_anim_timer(hwnd, st, &data);
            } else {
                st.sync_mascot(hwnd, &data, now);
                st.surface = None;
                if st.anim_timer_ms != 0 {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    st.anim_timer_ms = 0;
                }
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_HUD_SNAP => {
            let w_px = (st.w_dip as f32 * st.scale).round() as i32;
            let (dx, dy) = default_top_right_px(w_px, st.scale);
            st.x = dx;
            st.y = dy;
            render_hud(hwnd, st);
            LRESULT(0)
        }
        WM_HUD_WAKE => {
            if wparam.0 != 0 {
                wake_hud(hwnd, st, 6000);
            } else {
                st.awake = false;
                let _ = KillTimer(hwnd, TIMER_SLEEP);
                let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
                apply_click_through(hwnd, st, &data);
                render_hud(hwnd, st);
                sync_anim_timer(hwnd, st, &data);
            }
            LRESULT(0)
        }
        WM_HUD_QUIT => {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let enabled = client_animations_enabled();
            if enabled != st.client_animations {
                st.client_animations = enabled;
                let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
                st.step_animations(&data, Instant::now());
                render_hud(hwnd, st);
                sync_anim_timer(hwnd, st, &data);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_TOGGLE_HUD {
                (st.on_event)(HudEvent::ToggleVisibleHotkey);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_ALT_POLL => {
                    let alt_now = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                    if alt_now != st.alt_down {
                        st.alt_down = alt_now;
                        let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
                        apply_click_through(hwnd, st, &data);
                    }
                }
                TIMER_SLEEP => {
                    let _ = KillTimer(hwnd, TIMER_SLEEP);
                    if !st.dragging {
                        st.awake = false;
                        let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
                        apply_click_through(hwnd, st, &data);
                        render_hud(hwnd, st);
                        sync_anim_timer(hwnd, st, &data);
                    }
                }
                TIMER_TOPMOST => {
                    let vis = st.shared.lock().map(|g| g.visible).unwrap_or(false);
                    if vis {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                TIMER_ANIM => {
                    let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
                    let now = Instant::now();
                    st.step_animations(&data, now);
                    if data.visible {
                        render_hud(hwnd, st);
                    }
                    sync_anim_timer(hwnd, st, &data);
                }
                TIMER_MASCOT => {
                    if st.mascot_timer_running && st.anim_timer_ms != 16 {
                        if let Some(surface) = st.surface.as_mut() {
                            if surface.draw_mascot(&st.mascot, Instant::now()) {
                                surface.present(hwnd, st.x, st.y, st.cur_opacity, surface.sprite.bounds());
                            }
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let lx_px = (lparam.0 & 0xFFFF) as i16 as i32;
            let ly_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let lx = (lx_px as f32 / st.scale).round() as i32;
            let ly = (ly_px as f32 / st.scale).round() as i32;

            if pt_in_rect(lx, ly, &st.expand_btn_rect) {
                let next_exp = st.shared.lock().map(|g| !g.expanded).unwrap_or(true);
                wake_hud(hwnd, st, 7000);
                (st.on_event)(HudEvent::ToggleExpanded(next_exp));
                return LRESULT(0);
            }
            if pt_in_rect(lx, ly, &st.open_btn_rect) {
                if !st.awake {
                    wake_hud(hwnd, st, 6000);
                } else {
                    (st.on_event)(HudEvent::OpenDashboard);
                    SetTimer(hwnd, TIMER_SLEEP, 1500, None);
                }
                return LRESULT(0);
            }

            st.was_awake_at_down = st.awake;
            st.dragging = true;
            st.drag_moved = false;
            let _ = GetCursorPos(&mut st.drag_start_cursor);
            let mut wr: RECT = zeroed();
            let _ = GetWindowRect(hwnd, &mut wr);
            st.drag_start_win = POINT { x: wr.left, y: wr.top };
            SetCapture(hwnd);
            wake_hud(hwnd, st, 6500);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if st.dragging {
                let mut cur = POINT { x: 0, y: 0 };
                let _ = GetCursorPos(&mut cur);
                let dx = cur.x - st.drag_start_cursor.x;
                let dy = cur.y - st.drag_start_cursor.y;
                if !st.drag_moved && (dx.abs() >= 4 || dy.abs() >= 4) {
                    st.drag_moved = true;
                }
                if st.drag_moved {
                    let w_px = (st.w_dip as f32 * st.scale).round() as i32;
                    let h_px = (st.h_dip as f32 * st.scale).round() as i32;
                    let (nx, ny) = clamp_pos_px(
                        st.drag_start_win.x + dx,
                        st.drag_start_win.y + dy,
                        w_px,
                        h_px,
                    );
                    st.x = nx;
                    st.y = ny;
                    let _ = SetWindowPos(hwnd, HWND_TOPMOST, nx, ny, w_px, h_px, SWP_NOACTIVATE);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if st.dragging {
                let was_moved = st.drag_moved;
                let was_awake = st.was_awake_at_down;
                st.dragging = false;
                st.drag_moved = false;
                let _ = ReleaseCapture();

                if was_moved {
                    let x_dip = (st.x as f32 / st.scale).round() as i32;
                    let y_dip = (st.y as f32 / st.scale).round() as i32;
                    (st.on_event)(HudEvent::PositionSaved(x_dip, y_dip));
                    wake_hud(hwnd, st, 4500);
                } else if !was_awake {
                    wake_hud(hwnd, st, 6000);
                } else {
                    (st.on_event)(HudEvent::OpenDashboard);
                    SetTimer(hwnd, TIMER_SLEEP, 1500, None);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if st.awake {
                let delta = ((wparam.0 >> 16) as u16) as i16;
                let step = if delta > 0 { 16 } else { -16 };
                let next_w_dip = (st.w_dip + step).clamp(340, 540);
                if next_w_dip != st.w_dip {
                    let old_w_px = (st.w_dip as f32 * st.scale).round() as i32;
                    let new_w_px = (next_w_dip as f32 * st.scale).round() as i32;
                    let h_px = (st.h_dip as f32 * st.scale).round() as i32;
                    let right_edge = st.x + old_w_px;
                    st.w_dip = next_w_dip;
                    let (nx, ny) = clamp_pos_px(right_edge - new_w_px, st.y, new_w_px, h_px);
                    st.x = nx;
                    st.y = ny;
                    if let Ok(mut g) = st.shared.lock() {
                        g.width = next_w_dip;
                    }
                    (st.on_event)(HudEvent::WidthChanged(next_w_dip));
                    wake_hud(hwnd, st, 6000);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let cursor_id = if st.dragging {
                IDC_SIZEALL
            } else if st.awake {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            if let Ok(cur) = LoadCursorW(HINSTANCE::default(), cursor_id) {
                SetCursor(cur);
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            // Protect persistent native HUD from accidental Alt+F4 or external WM_CLOSE.
            // Only explicit WM_HUD_QUIT destroys this window.
            LRESULT(0)
        }
        WM_DESTROY => {
            windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn pt_in_rect(x: i32, y: i32, r: &RECT) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

// ============================================================================
// Formatters
// ============================================================================

fn fmt_vnd_vi(v: f64) -> String {
    let n = v.round().max(0.0) as u64;
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + 6);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out.push_str(" ₫");
    out
}

fn fmt_kwh_vi(kwh: f64, prefer_wh: bool) -> String {
    if prefer_wh && kwh < 1.0 {
        format!("{:.0} Wh", (kwh * 1000.0).max(0.0))
    } else {
        format!("{:.2} kWh", kwh.max(0.0)).replace('.', ",")
    }
}

fn fmt_kw_vi(w: f64) -> String {
    let kw = w / 1000.0;
    let raw = if kw.abs() >= 100.0 {
        format!("{:.1}", kw)
    } else {
        format!("{:.2}", kw)
    };
    let trimmed = raw.trim_end_matches('0').trim_end_matches('.');
    format!("{} kW", trimmed.replace('.', ","))
}

fn fmt_watts_vi(w: f64) -> String {
    let safe = if w.is_finite() { w.max(0.0) } else { 0.0 };
    if (safe * 10.0).round() >= 10_000.0 {
        fmt_kw_vi(safe)
    } else {
        format!("{:.1} W", safe).replace('.', ",")
    }
}

fn fmt_watts_int_vi(w: f64) -> String {
    let safe = if w.is_finite() { w.max(0.0) } else { 0.0 };
    if safe.round() >= 1000.0 {
        fmt_kw_vi(safe)
    } else {
        format!("{:.0} W", safe)
    }
}

fn short_cycle_label(cycle_label: &str) -> String {
    if let Some(rest) = cycle_label.strip_prefix("Tháng ") {
        let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !num.is_empty() {
            return format!("T{num}");
        }
    }
    cycle_label.chars().take(10).collect()
}

// ============================================================================
// GDI+ drawing primitives
// ============================================================================

struct HudFonts {
    fam_ui: *mut GpFontFamily,
    fam_mono: *mut GpFontFamily,
    watts: *mut GpFont,
    num: *mut GpFont,
    tile_val: *mut GpFont,
    sub: *mut GpFont,
    row: *mut GpFont,
    row_bold: *mut GpFont,
    badge: *mut GpFont,
    banner_title: *mut GpFont,
    tiny: *mut GpFont,
}

impl HudFonts {
    unsafe fn create() -> Self {
        let create_family = |primary: &str, fallback: &str| -> *mut GpFontFamily {
            let mut fam: *mut GpFontFamily = null_mut();
            let w1 = to_wide(primary);
            if GdipCreateFontFamilyFromName(PCWSTR(w1.as_ptr()), null_mut(), &mut fam) == GdipOk
                && !fam.is_null()
            {
                return fam;
            }
            let w2 = to_wide(fallback);
            let _ = GdipCreateFontFamilyFromName(PCWSTR(w2.as_ptr()), null_mut(), &mut fam);
            fam
        };

        let fam_ui = create_family("Be Vietnam Pro", "Segoe UI");
        let fam_mono = create_family("Cascadia Mono", "Consolas");

        let mk = |fam: *mut GpFontFamily, size: f32, bold: bool| -> *mut GpFont {
            let mut f: *mut GpFont = null_mut();
            let style = if bold { FontStyleBold.0 } else { FontStyleRegular.0 };
            GdipCreateFont(fam, size, style, UnitPixel, &mut f);
            f
        };

        Self {
            fam_ui,
            fam_mono,
            watts: mk(fam_mono, 16.0, true),
            num: mk(fam_mono, 13.0, true),
            tile_val: mk(fam_mono, 12.0, true),
            sub: mk(fam_ui, 11.0, false),
            row: mk(fam_ui, 12.0, false),
            row_bold: mk(fam_mono, 12.0, true),
            badge: mk(fam_ui, 11.0, true),
            banner_title: mk(fam_ui, 12.0, true),
            tiny: mk(fam_ui, 10.5, false),
        }
    }

    unsafe fn destroy(self) {
        GdipDeleteFont(self.watts);
        GdipDeleteFont(self.num);
        GdipDeleteFont(self.tile_val);
        GdipDeleteFont(self.sub);
        GdipDeleteFont(self.row);
        GdipDeleteFont(self.row_bold);
        GdipDeleteFont(self.badge);
        GdipDeleteFont(self.banner_title);
        GdipDeleteFont(self.tiny);
        GdipDeleteFontFamily(self.fam_ui);
        GdipDeleteFontFamily(self.fam_mono);
    }
}

const fn rect(x: f32, y: f32, width: f32, height: f32) -> RectF {
    RectF { X: x, Y: y, Width: width, Height: height }
}

unsafe fn fill_rects(g: *mut GpGraphics, rects: &[RectF], color: u32) {
    if rects.is_empty() {
        return;
    }
    let mut brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(color, &mut brush);
    GdipFillRectangles(g, brush as *mut GpBrush, rects.as_ptr(), rects.len() as i32);
    GdipDeleteBrush(brush as *mut GpBrush);
}

// Walk the same seven-point staircase around each corner. The console has
// three 3 DIP risers. Smaller plates use 2, 2 and 1 DIP for a 5 DIP cut.
unsafe fn stepped_path(bounds: RectF, outer: bool) -> *mut GpPath {
    let (a, b, c) = if outer { (9.0, 6.0, 3.0) } else { (5.0, 3.0, 1.0) };
    let corner = [(0.0, a), (c, a), (c, b), (b, b), (b, c), (a, c), (a, 0.0)];
    let (x, y) = (bounds.X, bounds.Y);
    let (right, bottom) = (x + bounds.Width, y + bounds.Height);
    let mut points = [PointF::default(); 28];
    for (i, (u, v)) in corner.into_iter().enumerate() {
        points[i] = PointF { X: x + u, Y: y + v };
        points[i + 7] = PointF { X: right - v, Y: y + u };
        points[i + 14] = PointF { X: right - u, Y: bottom - v };
        points[i + 21] = PointF { X: x + v, Y: bottom - u };
    }
    let mut path: *mut GpPath = null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
    GdipAddPathPolygon(path, points.as_ptr(), points.len() as i32);
    path
}

unsafe fn fill_shape(g: *mut GpGraphics, path: *mut GpPath, color: u32) {
    let mut brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(color, &mut brush);
    GdipFillPath(g, brush as *mut GpBrush, path);
    GdipDeleteBrush(brush as *mut GpBrush);
}

unsafe fn fill_plate(g: *mut GpGraphics, bounds: RectF, color: u32) {
    let path = stepped_path(bounds, false);
    fill_shape(g, path, color);
    GdipDeletePath(path);
}

unsafe fn text_width(g: *mut GpGraphics, text: &str, font: *mut GpFont) -> f32 {
    let wide = to_wide(text);
    let mut bounds = RectF::default();
    GdipMeasureString(
        g,
        PCWSTR(wide.as_ptr()),
        (wide.len() - 1) as i32,
        font,
        &rect(0.0, 0.0, 1024.0, 32.0),
        std::ptr::null(),
        &mut bounds,
        null_mut(),
        null_mut(),
    );
    bounds.Width.ceil()
}

unsafe fn draw_text_aligned(
    g: *mut GpGraphics,
    text: &str,
    font: *mut GpFont,
    argb: u32,
    rect: RectF,
    align: i32, // 0=near, 1=center, 2=far
    vcenter: bool,
) {
    if text.is_empty() || rect.Width <= 1.0 || rect.Height <= 1.0 {
        return;
    }
    let mut brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(argb, &mut brush);
    let mut fmt: *mut GpStringFormat = null_mut();
    GdipCreateStringFormat(0, 0, &mut fmt);
    GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap.0);
    GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
    GdipSetStringFormatAlign(
        fmt,
        match align {
            1 => StringAlignmentCenter,
            2 => StringAlignmentFar,
            _ => StringAlignmentNear,
        },
    );
    if vcenter {
        GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
    }
    let wide = to_wide(text);
    let len = (wide.len().saturating_sub(1)) as i32;
    GdipDrawString(
        g,
        PCWSTR(wide.as_ptr()),
        len,
        font,
        &rect,
        fmt,
        brush as *mut GpBrush,
    );
    GdipDeleteStringFormat(fmt);
    GdipDeleteBrush(brush as *mut GpBrush);
}

unsafe fn draw_text(
    g: *mut GpGraphics,
    text: &str,
    font: *mut GpFont,
    argb: u32,
    rect: RectF,
    right_align: bool,
) {
    draw_text_aligned(g, text, font, argb, rect, if right_align { 2 } else { 0 }, true);
}

unsafe fn draw_grip(g: *mut GpGraphics, x: f32, y: f32, active: bool, pal: &Palette) {
    let mut studs = [RectF::default(); 6];
    for (i, stud) in studs.iter_mut().enumerate() {
        *stud = rect(x + (i % 2) as f32 * 4.0, y + (i / 2) as f32 * 4.0, 2.0, 2.0);
    }
    fill_rects(g, &studs, if active { pal.accent } else { pal.text_sec });
}

// Batch each glyph's horizontal runs into one GDI+ call. Bit 8 is leftmost.
unsafe fn draw_glyph(
    g: *mut GpGraphics,
    rows: [u16; 9],
    x: f32,
    y: f32,
    size: f32,
    color: u32,
) {
    let mut runs = [RectF::default(); 45];
    let mut count = 0;
    for (dy, row) in rows.into_iter().enumerate() {
        let mut start = None;
        for dx in 0..=9 {
            if dx < 9 && row & (0x100 >> dx) != 0 {
                start.get_or_insert(dx);
            } else if let Some(left) = start.take() {
                runs[count] = rect(
                    x + left as f32 * size,
                    y + dy as f32 * size,
                    (dx - left) as f32 * size,
                    size,
                );
                count += 1;
            }
        }
    }
    fill_rects(g, &runs[..count], color);
}

unsafe fn draw_micro_actions(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    y_top: f32,
    expanded: bool,
    vertical: bool,
    pal: &Palette,
) {
    let w = st.w_dip;
    let yt = y_top.round() as i32;
    let (open_x, expand_x, expand_y) = if vertical {
        st.open_btn_rect = RECT { left: w - 29, top: yt, right: w - 6, bottom: yt + 19 };
        st.expand_btn_rect = RECT { left: w - 29, top: yt + 20, right: w - 6, bottom: yt + 39 };
        (w - 27, w - 27, yt + 20)
    } else {
        st.open_btn_rect = RECT { left: w - 50, top: yt - 1, right: w - 31, bottom: yt + 19 };
        st.expand_btn_rect = RECT { left: w - 30, top: yt - 1, right: w - 11, bottom: yt + 19 };
        (w - 48, w - 28, yt)
    };
    let open = [0, 0x01f, 0x003, 0x005, 0x009, 0x011, 0x020, 0x040, 0];
    let mut expand = [0, 0, 0x101, 0x082, 0x044, 0x028, 0x010, 0, 0];
    if expanded {
        expand.reverse();
    }
    let active = st.awake || st.dragging;
    let color = if active { pal.accent } else { pal.text_sec };
    for (x, y, glyph) in [(open_x, yt, open), (expand_x, expand_y, expand)] {
        let (x, y) = (x as f32, y as f32);
        fill_plate(g, rect(x, y, 17.0, 17.0), pal.tile_bg);
        draw_glyph(g, glyph, x + 4.0, y + 4.0, 1.0, color);
    }
}

// Twelve utilization cells show a proportional partial cell. The banner
// countdown uses the same geometry with 24 whole cells.
unsafe fn draw_meter(
    g: *mut GpGraphics,
    bounds: RectF,
    ratio: f32,
    color: u32,
    track: u32,
    countdown: bool,
) {
    let cells = if countdown { 24 } else { 12 };
    let mut value = ratio.clamp(0.0, 1.0) * cells as f32;
    if countdown {
        value = value.ceil();
    }
    let mut empty = [RectF::default(); 24];
    let mut filled = [RectF::default(); 24];
    let mut count = 0;
    let step = (bounds.Width + 2.0) / cells as f32;
    for i in 0..cells {
        let x = (bounds.X + step * i as f32).round();
        let right = (bounds.X + step * (i + 1) as f32).round() - 2.0;
        let cell = rect(x, bounds.Y, right - x, bounds.Height);
        empty[i] = cell;
        let fraction = (value - i as f32).clamp(0.0, 1.0);
        if fraction > 0.0 {
            filled[count] = rect(x, bounds.Y, cell.Width * fraction, bounds.Height);
            count += 1;
        }
    }
    fill_rects(g, &empty[..cells], track);
    fill_rects(g, &filled[..count], color);
}

struct Palette {
    light: bool,
    text_primary: u32,
    text_sec: u32,
    divider: u32,
    tile_bg: u32,
    accent: u32,
    green: u32,
    energy: u32,
    month: u32,
}

impl Palette {
    fn new(data: &HudRenderData) -> Self {
        let light = data.light_theme;
        let green = if light { 0xFF0D754B } else { 0xFF66DB99 };
        let month = match data.budget_status.as_str() {
            "exceeded" => if light { 0xFFB91C1C } else { 0xFFFF8785 },
            "warning" => if light { 0xFF975000 } else { 0xFFFFD173 },
            _ => green,
        };
        Self {
            light,
            text_primary: if light { 0xFF16253C } else { 0xFFF4F7FF },
            text_sec: if light { 0xFF435674 } else { 0xFFB6C6D9 },
            divider: if light { 0xFFD4DFEA } else { 0xFF2C3A4D },
            tile_bg: if light { 0xFFE9EFF6 } else { 0xFF1C2A3C },
            accent: data.mascot.accent(light),
            green,
            energy: if light { 0xFF135DA6 } else { 0xFF69B9FF },
            month,
        }
    }
}

unsafe fn draw_badge(
    g: *mut GpGraphics,
    bounds: RectF,
    text: &str,
    font: *mut GpFont,
    color: u32,
    alpha: f32,
) {
    fill_plate(g, bounds, with_alpha(color, (alpha * 28.0).round() as u8));
    draw_text_aligned(g, text, font, with_alpha(color, (alpha * 255.0).round() as u8), bounds, 1, true);
}

unsafe fn draw_banner(
    g: *mut GpGraphics,
    w: f32,
    pad: f32,
    banner_h: f32,
    content_alpha: f32,
    remaining_ratio: f32,
    banner: &HudBannerNotice,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
) {
    let alpha = content_alpha.clamp(0.0, 1.0);
    let fade = |color| with_alpha(color, (alpha * 255.0).round() as u8);
    let bounds = rect(13.0, pad + 5.0, w - 26.0, banner_h.round() - 7.0);
    if bounds.Height < 10.0 {
        return;
    }
    // The clip narrows with the envelope, so a closing notice never covers
    // the mascot or the controls beneath it.
    let mut saved = 0;
    GdipSaveGraphics(g, &mut saved);
    let path = stepped_path(bounds, false);
    fill_shape(g, path, fade(pal.tile_bg));
    GdipSetClipPath(g, path, CombineModeIntersect);
    GdipDeletePath(path);

    let x = bounds.X;
    let y = bounds.Y.round();
    let bottom = y + bounds.Height;
    draw_meter(
        g,
        rect(x + 8.0, bottom - 5.0, bounds.Width - 16.0, 2.0),
        remaining_ratio,
        fade(pal.accent),
        fade(pal.divider),
        true,
    );
    if bounds.Height >= 28.0 {
        draw_glyph(g, data.mascot.glyph(), x + 9.0, y + 13.0, 2.0, fade(pal.accent));

        let badge = banner.badge
            .split_whitespace()
            .map(|word| {
                let mut chars = word.chars();
                let initial = chars.next().unwrap_or_default();
                format!("{}{}", initial, chars.as_str().to_lowercase())
            })
            .collect::<Vec<_>>()
            .join(" ")
            .replace("Auto-boost", "Auto-Boost");
        let tx = x + 36.0;
        let avail = bounds.Width - 44.0;
        let badge_w = (text_width(g, &badge, fonts.badge) + 12.0).min(avail * 0.48);
        draw_badge(g, rect(tx, y + 4.0, badge_w, 19.0), &badge, fonts.badge, pal.accent, alpha);
        draw_text(
            g,
            &banner.title,
            fonts.banner_title,
            fade(pal.text_primary),
            rect(tx + badge_w + 6.0, y + 3.0, avail - badge_w - 6.0, 21.0),
            false,
        );
        draw_text(
            g,
            &banner.subtitle,
            fonts.sub,
            fade(pal.text_sec),
            rect(tx, y + 24.0, avail, 18.0),
            false,
        );
    }
    GdipRestoreGraphics(g, saved);
}

// Standard and Video share the live energy readout. Keep space for the
// 56 × 32 sprite even when the title is longer than the watt figure.
unsafe fn render_compact_body(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y: f32,
) {
    let w = st.w_dip as f32;
    let video = data.scene == HudSceneKind::Video;
    let offset = if video { 1.0 } else { 0.0 };
    draw_grip(g, 13.0, y + 16.0 - offset, st.awake || st.dragging, pal);
    draw_micro_actions(g, st, y + 6.0 - offset, data.expanded, true, pal);

    let x = mascot::RIGHT + 4.0;
    let space = w - 34.0 - x;
    let gap = if w < 380.0 { 6.0 } else { 8.0 };
    let col2_w = (space * 0.29).round();
    let col3_w = (space * 0.31).round().max(text_width(g, "Tiền hôm nay", fonts.sub) + 2.0);
    let col1_w = space - col2_w - col3_w - gap * 2.0;
    let col2_x = x + col1_w + gap;
    let col3_x = col2_x + col2_w + gap;
    let header = y + 8.0 - offset;
    fill_rects(
        g,
        &[
            rect(col2_x - gap * 0.5, header + 5.0, 1.0, 26.0),
            rect(col3_x - gap * 0.5, header + 5.0, 1.0, 26.0),
        ],
        pal.divider,
    );

    let watts = fmt_watts_vi(data.wall_watts);
    let watts_font = if text_width(g, &watts, fonts.watts) <= col1_w {
        fonts.watts
    } else {
        fonts.num
    };
    draw_text(g, &watts, watts_font, pal.text_primary, rect(x, header, col1_w, 22.0), false);

    let mode = if video {
        if data.auto_boost_active && col1_w < 102.0 {
            "Video · Boost"
        } else if data.auto_boost_active {
            "Video · Auto-Boost"
        } else if col1_w < 118.0 {
            "Video"
        } else {
            "Video · Toàn màn hình"
        }
    } else if data.mode_label.is_empty() {
        "Công suất"
    } else {
        data.mode_label.as_str()
    };
    let icon_width = if text_width(g, mode, fonts.sub) + 13.0 <= col1_w {
        draw_glyph(g, data.mascot.glyph(), x, header + 26.0, 1.0, pal.accent);
        13.0
    } else {
        0.0
    };
    draw_text(
        g,
        mode,
        fonts.sub,
        pal.accent,
        rect(x + icon_width, header + 21.0, col1_w - icon_width, 19.0),
        false,
    );
    for (left, width, value, label, color) in [
        (col2_x, col2_w, fmt_kwh_vi(data.today_kwh, false), "Hôm nay", pal.energy),
        (col3_x, col3_w, fmt_vnd_vi(data.today_vnd), "Tiền hôm nay", pal.green),
    ] {
        let font = if text_width(g, &value, fonts.num) <= width { fonts.num } else { fonts.tile_val };
        draw_text(g, &value, font, color, rect(left, header, width, 22.0), true);
        draw_text(g, label, fonts.sub, pal.text_sec, rect(left, header + 21.0, width, 19.0), true);
    }

    let y2 = y + 54.0 - offset;
    let y3 = y + 83.0 - offset;
    fill_rects(
        g,
        &[rect(14.0, y2 - 4.0, w - 28.0, 1.0), rect(14.0, y3 - 4.0, w - 28.0, 1.0)],
        pal.divider,
    );
    let month = format!("{} · {}", fmt_kwh_vi(data.month_kwh, false), fmt_vnd_vi(data.month_vnd));
    let month_w = text_width(g, &month, fonts.row_bold).min(w - 132.0);
    fill_rects(g, &[rect(15.0, y2 + 7.0, 4.0, 4.0)], pal.accent);
    draw_text(
        g,
        &format!("Tổng {}", data.cycle_label),
        fonts.row,
        pal.text_sec,
        rect(25.0, y2, w - 45.0 - month_w, 18.0),
        false,
    );
    draw_text(g, &month, fonts.row_bold, pal.month, rect(w - 14.0 - month_w, y2, month_w, 18.0), true);

    if video {
        let app = if data.scene_app_name.is_empty() { "Video toàn màn hình" } else { &data.scene_app_name };
        let hz = if data.refresh_hz >= 48 {
            format!("{} · {} Hz", data.power_plan_label, data.refresh_hz)
        } else {
            data.power_plan_label.clone()
        };
        let hz_width = text_width(g, &hz, fonts.sub);
        draw_text(
            g,
            &format!("Đang xem · {}", app),
            fonts.row,
            pal.text_sec,
            rect(14.0, y3, w - 36.0 - hz_width, 18.0),
            false,
        );
        draw_text(g, &hz, fonts.sub, pal.accent, rect(w - 14.0 - hz_width, y3, hz_width, 18.0), true);
        return;
    }

    let saving = data.saved_watts_now >= 0.5;
    let (badge, color) = if saving {
        (format!("-{}", fmt_watts_int_vi(data.saved_watts_now)), pal.green)
    } else if data.auto_boost_active {
        ("Auto-Boost".to_string(), pal.accent)
    } else {
        (String::new(), pal.accent)
    };
    let label_w = text_width(g, "Tiết kiệm", fonts.row);
    fill_rects(g, &[rect(15.0, y3 + 7.0, 4.0, 4.0)], color);
    draw_text(g, "Tiết kiệm", fonts.row, pal.text_sec, rect(25.0, y3, label_w, 18.0), false);
    let badge_x = 30.0 + label_w;
    let badge_w = if badge.is_empty() { 0.0 } else { text_width(g, &badge, fonts.badge) + 12.0 };
    if !badge.is_empty() {
        draw_badge(g, rect(badge_x, y3, badge_w, 18.0), &badge, fonts.badge, color, 1.0);
    }

    let (kwh, vnd) = if data.month_saved_kwh > data.today_saved_kwh + 0.005 {
        (data.month_saved_kwh, data.month_saved_vnd)
    } else {
        (data.today_saved_kwh, data.today_saved_vnd)
    };
    let value = format!("{} · {}", fmt_kwh_vi(kwh, true), fmt_vnd_vi(vnd));
    let left = badge_x + badge_w + 6.0;
    let width = w - 14.0 - left;
    let font = if text_width(g, &value, fonts.row_bold) <= width { fonts.row_bold } else { fonts.sub };
    draw_text(g, &value, font, pal.green, rect(left, y3, width, 18.0), true);
}

#[derive(Debug, Clone, PartialEq)]
struct WorkloadTileMetric {
    label: &'static str,
    util_text: String,
    meter_ratio: f32,
    temp_text: String,
    temp_color: u32,
}

const HUD_SHM_AGING_MS: i64 = crate::thermal::SHM_WARN_AGE_MS;

fn format_hud_temp_display(
    temp_c: f64,
    is_cpu: bool,
    cpu_temp_source: CpuTempSource,
    cpu_temp_age_ms: Option<i64>,
    _gpu_temp_source: GpuTempSource,
    tile_width: f32,
    light: bool,
    muted_color: u32,
) -> (String, u32) {
    if !temp_c.is_finite() || temp_c <= 1.0 {
        return ("—".into(), thermal_color_argb(0.0, light));
    }
    if is_cpu {
        if cpu_temp_source == CpuTempSource::AcpiZone {
            // Require tile_width >= 132 DIP so the temp rect (tile_width - 54 >= 78 DIP)
            // fits "ACPI 100°C" without ellipsis truncation.
            let text = if tile_width >= 132.0 {
                format!("ACPI {:.0}°C", temp_c)
            } else {
                format!("~{:.0}°C", temp_c)
            };
            return (text, muted_color);
        }
        if matches!(
            cpu_temp_source,
            CpuTempSource::ShmIntelMsr | CpuTempSource::ShmAmdSmn
        ) && cpu_temp_age_ms
            .map(|age| age >= HUD_SHM_AGING_MS)
            .unwrap_or(false)
        {
            return (format!("{:.0}°C", temp_c), muted_color);
        }
    }
    (format!("{:.0}°C", temp_c), thermal_color_argb(temp_c, light))
}

fn build_workload_tile_metrics(
    data: &HudRenderData,
    tile_width: f32,
    light: bool,
    muted_color: u32,
) -> [WorkloadTileMetric; 2] {
    let format_util_watts = |util_pct: Option<f64>, watts: f64| -> String {
        match util_pct {
            Some(u) if tile_width >= 108.0 => format!("{:.0}% · {}", u, fmt_watts_int_vi(watts)),
            Some(u) => format!("{:.0}% {}", u, fmt_watts_int_vi(watts).replace(' ', "")),
            None if tile_width >= 108.0 => format!("— · {}", fmt_watts_int_vi(watts)),
            None => format!("— {}", fmt_watts_int_vi(watts).replace(' ', "")),
        }
    };

    let (cpu_temp_text, cpu_temp_color) = format_hud_temp_display(
        data.cpu_temp_c,
        true,
        data.cpu_temp_source,
        data.cpu_temp_age_ms,
        data.gpu_temp_source,
        tile_width,
        light,
        muted_color,
    );
    let cpu = WorkloadTileMetric {
        label: "CPU",
        util_text: format_util_watts(Some(data.cpu_util_pct), data.cpu_watts),
        meter_ratio: (data.cpu_util_pct / 100.0) as f32,
        temp_text: cpu_temp_text,
        temp_color: cpu_temp_color,
    };

    let (gpu_temp_text, gpu_temp_color) = format_hud_temp_display(
        data.gpu_temp_c,
        false,
        data.cpu_temp_source,
        data.cpu_temp_age_ms,
        data.gpu_temp_source,
        tile_width,
        light,
        muted_color,
    );
    let gpu_util_opt = if data.gpu_util_source == GpuUtilSource::Unavailable {
        None
    } else {
        Some(data.gpu_util_pct)
    };
    let gpu = WorkloadTileMetric {
        label: "GPU",
        util_text: format_util_watts(gpu_util_opt, data.gpu_watts),
        meter_ratio: gpu_util_opt.map(|u| (u / 100.0) as f32).unwrap_or(0.0),
        temp_text: gpu_temp_text,
        temp_color: gpu_temp_color,
    };

    if data.scene == HudSceneKind::Game {
        [gpu, cpu]
    } else {
        [cpu, gpu]
    }
}

unsafe fn render_workload_body(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y: f32,
) {
    let w = st.w_dip as f32;
    let game = data.scene == HudSceneKind::Game;
    let edit = data.mascot == super::HudMascot::Edit;
    draw_grip(g, 12.0, y + 10.0, st.awake || st.dragging, pal);
    draw_micro_actions(g, st, y + 8.5, data.expanded, false, pal);

    let label = if game && w < 380.0 {
        "Game"
    } else if game {
        "Game Mode"
    } else if edit {
        "Edit"
    } else {
        "Render"
    };
    let badge_x = mascot::RIGHT + 4.0;
    let badge_w = text_width(g, label, fonts.badge) + 12.0;
    let header = y + 7.0;
    draw_badge(g, rect(badge_x, header, badge_w, 20.0), label, fonts.badge, pal.accent, 1.0);

    let spec = if game && data.refresh_hz >= 48 {
        if w >= 412.0 {
            format!("{} · {} Hz", data.power_plan_label, data.refresh_hz)
        } else {
            format!("{} Hz", data.refresh_hz)
        }
    } else if !game && data.gpu_encode_pct >= 10.0 {
        format!("ENC {:.0}%", data.gpu_encode_pct)
    } else {
        data.power_plan_label.clone()
    };
    let spec_w = text_width(g, &spec, fonts.sub);
    let spec_x = w - 54.0 - spec_w;
    draw_text(g, &spec, fonts.sub, pal.text_sec, rect(spec_x, header, spec_w, 20.0), true);
    let app_x = badge_x + badge_w + 6.0;
    let name = if !data.scene_app_name.is_empty() {
        data.scene_app_name.as_str()
    } else if !data.top_app_name.is_empty() {
        data.top_app_name.as_str()
    } else if game {
        "Đang chơi game"
    } else if edit {
        "Dựng video"
    } else {
        "Tác vụ dựng hình nặng"
    };
    draw_text(
        g,
        name,
        if w < 380.0 { fonts.sub } else { fonts.row },
        pal.text_primary,
        rect(app_x, header, spec_x - app_x - 4.0, 20.0),
        false,
    );

    // Game prioritizes GPU. Render and Edit prioritize CPU and show RAM load.
    let tile_y = y + 37.0;
    let tile_h = if game { 54.0 } else { 56.0 };
    let tw = (w - 38.0) / 3.0;
    let metrics = build_workload_tile_metrics(data, tw, pal.light, pal.text_sec);
    for (i, metric) in metrics.into_iter().enumerate() {
        let left = (13.0 + i as f32 * (tw + 6.0)).round();
        let right = (13.0 + i as f32 * (tw + 6.0) + tw).round();
        let width = right - left;
        let color = if game {
            temperature::colors(pal.light)[i]
        } else if i == 0 { pal.accent } else { pal.energy };
        fill_plate(g, rect(left, tile_y, width, tile_h), pal.tile_bg);
        fill_rects(g, &[rect(left + 8.0, tile_y + 12.0, 4.0, 4.0)], color);
        draw_text(g, metric.label, fonts.badge, pal.text_sec, rect(left + 16.0, tile_y + 5.0, 30.0, 17.0), false);
        draw_text(
            g,
            &metric.temp_text,
            fonts.badge,
            metric.temp_color,
            rect(left + 46.0, tile_y + 5.0, (right - 8.0) - (left + 46.0), 17.0),
            true,
        );
        draw_text(
            g,
            &metric.util_text,
            fonts.tile_val,
            pal.text_primary,
            rect(left + 8.0, tile_y + 21.0, width - 16.0, 19.0),
            false,
        );
        draw_meter(
            g,
            rect(left + 8.0, tile_y + tile_h - 11.0, width - 16.0, 4.0),
            metric.meter_ratio,
            color,
            pal.divider,
            false,
        );
    }

    let left = (w - 13.0 - tw).round();
    let width = w - 13.0 - left;
    fill_plate(g, rect(left, tile_y, width, tile_h), pal.tile_bg);
    fill_rects(g, &[rect(left + 8.0, tile_y + 12.0, 4.0, 4.0)], pal.green);
    draw_text(
        g,
        if game { "Tổng PC" } else { "RAM" },
        fonts.badge,
        pal.text_sec,
        rect(left + 16.0, tile_y + 5.0, width - 24.0, 17.0),
        false,
    );
    draw_text(
        g,
        &if game { fmt_watts_vi(data.wall_watts) } else if data.ram_total_gb > 0.5 {
            format!("{:.1} GB", data.ram_used_gb).replace('.', ",")
        } else { "—".into() },
        fonts.num,
        pal.text_primary,
        rect(left + 8.0, tile_y + 20.0, width - 16.0, 19.0),
        false,
    );
    if game {
        draw_text(
            g,
            &fmt_vnd_vi(data.today_vnd),
            fonts.sub,
            pal.green,
            rect(left + 8.0, tile_y + 36.0, width - 16.0, 16.0),
            false,
        );
    } else {
        let ram = if data.ram_total_gb > 0.5 {
            format!("{:.0}%", data.ram_used_gb * 100.0 / data.ram_total_gb)
        } else {
            "—".into()
        };
        draw_text(
            g,
            &ram,
            fonts.sub,
            pal.text_sec,
            rect(left + 47.0, tile_y + 5.0, width - 55.0, 17.0),
            true,
        );
        let load = if data.ram_total_gb > 0.5 { data.ram_used_gb / data.ram_total_gb } else { 0.0 };
        draw_meter(
            g,
            rect(left + 8.0, tile_y + tile_h - 11.0, width - 16.0, 4.0),
            load as f32,
            pal.green,
            pal.divider,
            false,
        );
    }

    let mut footer = tile_y + tile_h + 5.0;
    if game {
        temperature::draw(g, data, pal, fonts, w, footer);
        footer += super::scene::GAME_CHART_DIP as f32;
    }
    fill_rects(g, &[rect(14.0, footer - 2.0, w - 28.0, 1.0)], pal.divider);
    let today = format!("Hôm nay {} · {}", fmt_kwh_vi(data.today_kwh, false), fmt_vnd_vi(data.today_vnd));
    let month = format!(
        "{}: {} · {}",
        short_cycle_label(&data.cycle_label),
        fmt_kwh_vi(data.month_kwh, false),
        fmt_vnd_vi(data.month_vnd),
    );
    let energy_w = w - 34.0;
    let month_w = text_width(g, &month, fonts.sub).min(energy_w * 0.56);
    let today_w = energy_w - month_w;
    let font = if text_width(g, &today, fonts.sub) <= today_w { fonts.sub } else { fonts.tiny };
    draw_text(g, &today, font, pal.energy, rect(14.0, footer + 2.0, today_w, 18.0), false);
    draw_text(g, &month, font, pal.month, rect(w - 14.0 - month_w, footer + 2.0, month_w, 18.0), true);

    let status = if game && data.ram_total_gb > 0.5 {
        format!("RAM {:.1}/{:.0} GB", data.ram_used_gb, data.ram_total_gb).replace('.', ",")
    } else if game {
        "Tải CPU và GPU".to_string()
    } else {
        format!("Tổng PC · {}", fmt_watts_vi(data.wall_watts))
    };
    let boost = if data.auto_boost_active {
        if game {
            match data.boost_reason.as_deref() {
                Some(r) if !r.is_empty() => format!("Auto-Boost · {r}"),
                _ => "Auto-Boost đang bật".to_string(),
            }
        } else {
            if edit { "Auto-Boost · Dựng video" } else { "Auto-Boost · Render" }.to_string()
        }
    } else if game && data.saved_watts_now >= 0.5 {
        format!("Tiết kiệm -{}", fmt_watts_int_vi(data.saved_watts_now).replace(' ', ""))
    } else {
        format!("Chế độ {}", data.mode_label)
    };
    let right_w = text_width(g, &boost, fonts.sub).min(energy_w * 0.56);
    draw_text(g, &status, fonts.sub, pal.text_sec, rect(14.0, footer + 21.0, energy_w - right_w, 18.0), false);
    draw_text(g, &boost, fonts.sub, pal.accent, rect(w - 14.0 - right_w, footer + 21.0, right_w, 18.0), true);
}

unsafe fn render_expanded_drawer(
    g: *mut GpGraphics,
    w: f32,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y: f32,
) {
    let bar_w = w - 28.0;
    let total = (data.cat_compute + data.cat_display + data.cat_peripheral + data.cat_system).max(1.0);
    let segments = [
        (data.cat_compute, pal.energy, "CPU/GPU"),
        (data.cat_display, if pal.light { 0xFF00717A } else { 0xFF55DBE2 }, "Màn hình"),
        (data.cat_peripheral, if pal.light { 0xFF975000 } else { 0xFFFFD173 }, "Ngoại vi"),
        (data.cat_system, if pal.light { 0xFF6C3EC1 } else { 0xFFBF99FF }, "PSU/Khác"),
    ];
    fill_rects(
        g,
        &[
            rect(14.0, y - 4.0, bar_w, 1.0),
            rect(14.0, y + 2.0, bar_w, 6.0),
            rect(14.0, y + 48.0, bar_w, 1.0),
        ],
        pal.divider,
    );
    let col_w = bar_w / 4.0;
    let mut cursor = 14.0;
    for (i, (watts, color, label)) in segments.into_iter().enumerate() {
        let end = (cursor + bar_w * (watts / total).clamp(0.0, 1.0) as f32).min(w - 14.0);
        let width = end.round() - cursor.round();
        if width >= 1.0 {
            fill_rects(g, &[rect(cursor.round(), y + 2.0, (width - 1.0).max(1.0), 6.0)], color);
        }
        cursor = end;
        let x = 14.0 + i as f32 * col_w;
        draw_text(g, label, fonts.sub, color, rect(x, y + 10.0, col_w, 18.0), false);
        draw_text(
            g,
            &fmt_watts_int_vi(watts),
            fonts.row_bold,
            pal.text_primary,
            rect(x, y + 27.0, col_w, 18.0),
            false,
        );
    }

    let name = if data.top_app_name.is_empty() { "—" } else { &data.top_app_name };
    draw_text(
        g,
        &format!("Top app: {}", name),
        fonts.sub,
        pal.text_sec,
        rect(14.0, y + 51.0, bar_w - 80.0, 18.0),
        false,
    );
    if data.top_app_watts > 0.05 {
        draw_text(
            g,
            &fmt_watts_vi(data.top_app_watts),
            fonts.row_bold,
            pal.text_primary,
            rect(w - 90.0, y + 51.0, 76.0, 18.0),
            true,
        );
    }

    let label = if w < 390.0 { "Mức gốc" } else { "Nếu không setup" };
    let baseline = format!("{}: {}", label, fmt_watts_vi(data.baseline_wall_watts));
    let detail = format!(
        "Hôm nay -{} · Tháng -{}",
        fmt_kwh_vi(data.today_saved_kwh, true),
        fmt_vnd_vi(data.month_saved_vnd),
    );
    let base_w = text_width(g, &baseline, fonts.sub);
    let width = bar_w - base_w - 6.0;
    let font = if text_width(g, &detail, fonts.sub) <= width { fonts.sub } else { fonts.tiny };
    draw_text(g, &baseline, fonts.sub, pal.text_sec, rect(14.0, y + 70.0, base_w, 17.0), false);
    draw_text(g, &detail, font, pal.green, rect(w - 14.0 - width, y + 70.0, width, 17.0), true);
}

// ============================================================================
// Main Layered Window Renderer
// ============================================================================

// Keep the current top-down DIB selected until the HUD changes size or is hidden.
// The sprite owns only its small clean background, so each tick can restore it
// and stamp the next frame without recreating fonts, brushes or the whole HUD.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
    sprite: mascot::Sprite,
}

impl Surface {
    unsafe fn new(width: i32, height: i32) -> Option<Self> {
        let dc = CreateCompatibleDC(HDC::default());
        if dc.is_invalid() {
            return None;
        }
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = width;
        bi.bmiHeader.biHeight = -height;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;
        let mut bits = null_mut();
        let Ok(bitmap) = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return None;
        };
        let previous = SelectObject(dc, bitmap);
        if previous.is_invalid() || bits.is_null() {
            let _ = DeleteDC(dc);
            let _ = DeleteObject(bitmap);
            return None;
        }
        Some(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast(),
            width,
            height,
            sprite: mascot::Sprite::default(),
        })
    }

    unsafe fn draw_mascot(&mut self, clock: &mascot::Clock, now: Instant) -> bool {
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts_mut(
            self.bits,
            self.width as usize * self.height as usize * 4,
        );
        self.sprite.draw(pixels, clock, now)
    }

    unsafe fn present(&self, hwnd: HWND, x: i32, y: i32, opacity: f32, dirty: Option<RECT>) -> bool {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity.clamp(0.15, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let dest = POINT { x, y };
        let size = SIZE { cx: self.width, cy: self.height };
        let origin = POINT::default();
        if let Some(bounds) = dirty {
            // Keep the original window geometry and dimming. Only submit the
            // sprite's physical pixels between full telemetry paints.
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                pptDst: &dest,
                psize: &size,
                hdcSrc: self.dc,
                pptSrc: &origin,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &bounds,
                ..Default::default()
            };
            if UpdateLayeredWindowIndirect(hwnd, &info).as_bool() {
                return true;
            }
        }
        UpdateLayeredWindow(
            hwnd,
            HDC::default(),
            Some(&dest),
            Some(&size),
            self.dc,
            Some(&origin),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        ).is_ok()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.dc);
        }
    }
}

unsafe fn render_hud(hwnd: HWND, st: &mut HudWndState) {
    let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
    let now = Instant::now();
    st.sync_mascot(hwnd, &data, now);
    if data.visible {
        paint_hud(st, &data, now);
        if let Some(surface) = &st.surface {
            surface.present(hwnd, st.x, st.y, st.cur_opacity, None);
        }
    }
}

unsafe fn paint_hud(st: &mut HudWndState, data: &HudRenderData, now: Instant) {
    let banner_state = st.banner_metrics(now);
    let banner_h = banner_state
        .as_ref()
        .map(|(hf, _, _)| (BANNER_FULL_H_DIP * hf).max(0.0))
        .unwrap_or(0.0);

    let scene_slide_y = st
        .scene_transition_started
        .map(|started| {
            let p = (now.saturating_duration_since(started).as_millis() as f32 / SCENE_TRANSITION_MS)
                .clamp(0.0, 1.0);
            (1.0 - ease_out_cubic(p)) * 7.0
        })
        .unwrap_or(0.0);

    let w = st.w_dip;
    let h = st.h_dip.max(96);
    let w_px = (w as f32 * st.scale).round() as i32;
    let h_px = (h as f32 * st.scale).round() as i32;
    if w_px <= 0 || h_px <= 0 {
        return;
    }

    let surface = st.surface.take().filter(|surface| surface.width == w_px && surface.height == h_px);
    let Some(mut surface) = surface.or_else(|| Surface::new(w_px, h_px)) else {
        return;
    };

    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(surface.dc, &mut g) != GdipOk || g.is_null() {
        return;
    }
    GdipSetSmoothingMode(g, SmoothingModeNone);
    GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
    GdipGraphicsClear(g, 0x00000000);
    GdipScaleWorldTransform(g, st.scale, st.scale, MatrixOrderPrepend);

    let pal = Palette::new(data);
    let pad = 3.0;
    let wf = w as f32;
    let hf = h as f32;
    let pw = wf - pad * 2.0;
    let ph = hf - pad * 2.0;
    let keyline = if st.awake || st.dragging {
        st.cur_accent
    } else if pal.light {
        0xFF9CACBF
    } else {
        0xFF45576E
    };
    let outer = stepped_path(rect(pad, pad, pw, ph), true);
    fill_shape(g, outer, keyline);
    GdipDeletePath(outer);
    let inner = stepped_path(rect(pad + 1.0, pad + 1.0, pw - 2.0, ph - 2.0), true);
    fill_shape(g, inner, if pal.light { 0xFFF8FAFC } else { 0xFF101826 });
    GdipSetClipPath(g, inner, CombineModeReplace);
    GdipDeletePath(inner);

    fill_rects(
        g,
        &[rect(16.0, 5.0, 3.0, 3.0), rect(21.0, 5.0, 3.0, 3.0), rect(26.0, 5.0, 3.0, 3.0)],
        st.cur_accent,
    );

    let fonts = HudFonts::create();
    if let (Some((_, alpha, remaining)), Some(banner)) = (banner_state, &st.active_banner) {
        draw_banner(g, wf, pad, banner_h, alpha, remaining, banner, data, &pal, &fonts);
    }
    let y_body = (pad + banner_h + scene_slide_y).round();
    match data.scene {
        HudSceneKind::Standard | HudSceneKind::Video => {
            render_compact_body(g, st, data, &pal, &fonts, y_body);
        }
        HudSceneKind::Game | HudSceneKind::Render => {
            render_workload_body(g, st, data, &pal, &fonts, y_body);
        }
    }

    if data.expanded {
        let exp_offset = match data.scene {
            HudSceneKind::Standard => 112.0,
            HudSceneKind::Game => 142.0 + super::scene::GAME_CHART_DIP as f32,
            HudSceneKind::Render => 144.0,
            HudSceneKind::Video => 108.0,
        };
        let y_exp = y_body + exp_offset;
        if y_exp + 20.0 < hf {
            render_expanded_drawer(g, wf, data, &pal, &fonts, y_exp);
        }
    }

    GdipResetClip(g);

    fonts.destroy();
    GdipDeleteGraphics(g);

    let sprite_y = y_body + match data.scene {
        HudSceneKind::Standard | HudSceneKind::Video => 8.0,
        HudSceneKind::Game | HudSceneKind::Render => 3.0,
    };
    let _ = GdiFlush();
    let pixels = std::slice::from_raw_parts(surface.bits, w_px as usize * h_px as usize * 4);
    surface.sprite.capture(pixels, w_px as usize, st.scale, sprite_y);
    surface.draw_mascot(&st.mascot, now);
    st.surface = Some(surface);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::HudMascot;
    use std::time::Duration;

    // Renders the native DIB directly, without creating a window or loading any settings.
    #[test]
    #[ignore = "writes offscreen HUD previews to the system temporary directory"]
    fn capture_hud_previews() {
        let output = std::env::temp_dir().join(format!("wattpulse-hud-{}", std::process::id()));
        std::fs::create_dir_all(&output).unwrap();
        println!("{}", output.display());
        unsafe {
            let mut token = 0;
            let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
            assert_eq!(GdiplusStartup(&mut token, &input, null_mut()), GdipOk);
            for (scene, mode, app) in [
                (HudSceneKind::Standard, "balanced", "Firefox"),
                (HudSceneKind::Standard, "freedom", "Firefox"),
                (HudSceneKind::Standard, "eco", "Firefox"),
                (HudSceneKind::Standard, "ultra", "Firefox"),
                (HudSceneKind::Game, "freedom", "Space Rangers"),
                (HudSceneKind::Render, "freedom", "Blender"),
                (HudSceneKind::Render, "freedom", "DaVinci Resolve Studio 19"),
                (HudSceneKind::Video, "freedom", "Google Chrome"),
            ] {
                for (width, scale, expanded, light_theme) in [
                    (340, 1.0, false, false),
                    (340, 1.0, false, true),
                    (412, 1.25, true, true),
                    (412, 1.0, true, false),
                    (540, 1.0, true, false),
                    (540, 1.0, true, true),
                ] {
                    let mut data = HudRenderData {
                        scene,
                        scene_app_name: app.into(),
                        mascot: HudMascot::for_scene(scene, mode, app),
                        mode_label: crate::automation::get_mode_meta(mode).name.to_string(),
                        width,
                        expanded,
                        light_theme,
                        wall_watts: 284.6,
                        today_kwh: 2.46,
                        today_vnd: 7210.0,
                        month_kwh: 92.44,
                        month_vnd: 259880.0,
                        cycle_label: "Tháng 12".into(),
                        saved_watts_now: 14.0,
                        today_saved_kwh: 0.43,
                        month_saved_kwh: 5.42,
                        month_saved_vnd: 13932.0,
                        baseline_wall_watts: 298.6,
                        top_app_name: app.into(),
                        top_app_watts: 134.6,
                        cat_compute: 170.0,
                        cat_display: 45.0,
                        cat_peripheral: 14.0,
                        cat_system: 55.6,
                        cpu_watts: 72.0,
                        cpu_temp_c: 65.0,
                        cpu_temp_source: CpuTempSource::ShmIntelMsr,
                        cpu_util_pct: 76.0,
                        gpu_watts: 98.0,
                        gpu_temp_c: 71.0,
                        gpu_temp_source: GpuTempSource::Nvml,
                        gpu_util_pct: 84.0,
                        gpu_util_source: GpuUtilSource::Nvml,
                        gpu_encode_pct: 54.0,
                        ram_used_gb: 14.5,
                        ram_total_gb: 32.0,
                        refresh_hz: 144,
                        auto_boost_active: scene != HudSceneKind::Standard,
                        ..Default::default()
                    };
                    if scene == HudSceneKind::Game {
                        data.thermal_history = Arc::new(temperature::fixture());
                    }
                    let shared = Arc::new(Mutex::new(data.clone()));
                    let mut st = HudWndState::new(shared, Arc::new(|_| {}), &data, scale, 0, 0);
                    let now = Instant::now();
                    st.awake = expanded;
                    st.mascot.set(data.mascot.row(), data.mascot.frame_ms(), now);
                    paint_hud(&mut st, &data, now);
                    for button in [st.open_btn_rect, st.expand_btn_rect] {
                        assert!(button.left > mascot::RIGHT as i32 && button.right <= width);
                        assert!(button.top >= 0 && button.bottom <= st.h_dip);
                        assert!(pt_in_rect(
                            (button.left + button.right) / 2,
                            (button.top + button.bottom) / 2,
                            &button,
                        ));
                    }
                    let surface = st.surface.as_mut().unwrap();
                    surface.draw_mascot(&st.mascot, now + Duration::from_millis(data.mascot.frame_ms() * 3));
                    let mut rgba = std::slice::from_raw_parts(
                        surface.bits,
                        surface.width as usize * surface.height as usize * 4,
                    ).to_vec();
                    for px in rgba.chunks_exact_mut(4) {
                        px.swap(0, 2);
                        let alpha = u16::from(px[3]);
                        if alpha > 0 {
                            for channel in &mut px[..3] {
                                *channel = (u16::from(*channel) * 255 / alpha).min(255) as u8;
                            }
                        }
                    }
                    let theme = if light_theme { "light" } else { "dark" };
                    let name = format!("{:?}-{width}-{theme}.png", data.mascot).to_lowercase();
                    let file = std::fs::File::create(output.join(name)).unwrap();
                    let mut encoder = png::Encoder::new(file, surface.width as u32, surface.height as u32);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
                    if width == 340 && !light_theme {
                        // Raw DIB strip for reviewing every native frame at its real cadence.
                        use std::io::Write;
                        let name = format!("{:?}-{width}.bgra", data.mascot).to_lowercase();
                        let mut frames = std::fs::File::create(output.join(name)).unwrap();
                        for i in 0..12 {
                            surface.draw_mascot(&st.mascot, now + Duration::from_millis(data.mascot.frame_ms() * i));
                            frames.write_all(std::slice::from_raw_parts(surface.bits, rgba.len())).unwrap();
                        }
                    }
                }
            }
            GdiplusShutdown(token);
        }
    }

    #[test]
    fn banner_paints_only_on_transitions_or_countdown_boundaries() {
        let mut data = HudRenderData { visible: true, ..Default::default() };
        let shared = Arc::new(Mutex::new(data.clone()));
        let mut st = HudWndState::new(shared, Arc::new(|_| {}), &data, 1.0, 0, 0);
        let now = Instant::now();
        let mut tracker = crate::hud::HudSceneTracker::new();
        tracker.preview_power_art("eco", 0);
        data.banner = tracker.latest_banner().cloned();
        data.mascot = HudMascot::Eco;
        st.client_animations = true;
        st.sync_from_data(&data, now);
        let mut t = 0;
        let mut paints = 0;
        loop {
            let at = now + Duration::from_millis(t);
            st.step_animations(&data, at);
            let delay = st.next_paint_ms(&data, at);
            if delay == 0 { break; }
            t += u64::from(delay);
            paints += 1;
            assert!(t < 11_000);
        }
        assert!(t >= 10_000 && paints < 120);
        assert_eq!(st.mascot_interval_ms(&data), HudMascot::Eco.frame_ms());
        println!("10s preview: {paints} full timer paints, fixed 16ms: {}", t.div_ceil(16));

        st.client_animations = false;
        tracker.preview_power_art("freedom", 0);
        data.banner = tracker.latest_banner().cloned();
        st.sync_from_data(&data, now);
        st.step_animations(&data, now);
        assert_eq!(st.next_paint_ms(&data, now), 10_000);
        assert_eq!(st.mascot_interval_ms(&data), 0);
        let end = now + Duration::from_secs(10);
        st.step_animations(&data, end);
        assert_eq!(st.next_paint_ms(&data, end), 0);
        assert!(st.active_banner.is_none());
    }

    #[test]
    fn visible_mascot_keeps_looping_without_the_full_window_timer() {
        let mut data = HudRenderData {
            scene: HudSceneKind::Render, mascot: HudMascot::Edit, ..Default::default()
        };
        let shared = Arc::new(Mutex::new(data.clone()));
        let mut st = HudWndState::new(shared, Arc::new(|_| {}), &data, 1.0, 0, 0);
        st.client_animations = true;
        let start = Instant::now();
        for activity in [HudMascot::Edit, HudMascot::Render, HudMascot::Game,
            HudMascot::Video, HudMascot::Balanced, HudMascot::Freedom, HudMascot::Eco, HudMascot::Ultra]
        {
            data.mascot = activity;
            st.sync_from_data(&data, start);
            st.cur_accent = activity.accent(data.light_theme);
            let ms = st.mascot_interval_ms(&data);
            assert_eq!(ms, activity.frame_ms());
            assert!(st.mascot.set(activity.row(), ms, start));
            for t in [1500, 10_500, 30_000, 60_500] {
                let now = start + Duration::from_millis(t);
                st.sync_from_data(&data, now);
                assert_eq!(st.next_paint_ms(&data, now), 0);
                let interval = st.mascot_interval_ms(&data);
                assert!(!st.mascot.set(activity.row(), interval, now));
                assert_eq!(st.mascot.frame(now), (t / ms % 12) as usize);
                assert_ne!(st.mascot.frame(now), st.mascot.frame(now + Duration::from_millis(ms)));
            }
        }
        data.visible = false;
        assert_eq!(st.mascot_interval_ms(&data), 0);
        data.visible = true;
        st.client_animations = false;
        st.awake = true;
        assert_eq!(st.mascot_interval_ms(&data), 0);
    }

    #[test]
    fn formats_watts_in_kw_at_or_above_1000w() {
        assert_eq!(fmt_watts_vi(125.4), "125,4 W");
        assert_eq!(fmt_watts_vi(999.9), "999,9 W");
        assert_eq!(fmt_watts_vi(1000.0), "1 kW");
        assert_eq!(fmt_watts_vi(1250.0), "1,25 kW");
        assert_eq!(fmt_watts_vi(1500.0), "1,5 kW");
        assert_eq!(fmt_watts_vi(125400.0), "125,4 kW");
        assert_eq!(fmt_watts_int_vi(999.0), "999 W");
        assert_eq!(fmt_watts_int_vi(999.6), "1 kW");
        assert_eq!(fmt_watts_int_vi(1000.0), "1 kW");
        assert_eq!(fmt_watts_int_vi(1250.0), "1,25 kW");
    }

    #[test]
    fn workload_tiles_preserve_order_raw_temp_steps_and_gpu_util_availability() {
        let muted = 0xFFB6C6D9;

        // Game Mode: GPU first, CPU second; raw round-only temperatures with no smoothing
        let mut data = HudRenderData {
            scene: HudSceneKind::Game,
            cpu_util_pct: 48.0,
            cpu_watts: 65.0,
            cpu_temp_c: 81.0,
            cpu_temp_source: CpuTempSource::ShmIntelMsr,
            cpu_temp_age_ms: Some(1_200),
            gpu_util_pct: 0.0,
            gpu_util_source: GpuUtilSource::Nvml,
            gpu_watts: 15.0,
            gpu_temp_c: 75.71,
            gpu_temp_source: GpuTempSource::Nvml,
            ..Default::default()
        };
        let t1 = build_workload_tile_metrics(&data, 124.0, false, muted);
        assert_eq!(t1[0].label, "GPU");
        assert_eq!(t1[1].label, "CPU");
        assert_eq!(t1[0].util_text, "0% · 15 W");
        assert_eq!(t1[0].temp_text, "76°C");
        assert_eq!(t1[1].temp_text, "81°C");
        assert_eq!(t1[1].temp_color, thermal_color_argb(81.0, false));

        // Raw step drops pass through immediately without EMA or clamping (81->67, 76->64, 61.08->61°C)
        data.cpu_temp_c = 67.0;
        data.gpu_temp_c = 64.0;
        let t2 = build_workload_tile_metrics(&data, 124.0, false, muted);
        assert_eq!(t2[0].temp_text, "64°C");
        assert_eq!(t2[1].temp_text, "67°C");

        data.cpu_temp_c = 61.08;
        let t3 = build_workload_tile_metrics(&data, 124.0, false, muted);
        assert_eq!(t3[1].temp_text, "61°C");

        // Render Mode: CPU first, GPU second; Unavailable GPU util formats "—" (never "0%")
        data.scene = HudSceneKind::Render;
        data.gpu_util_source = GpuUtilSource::Unavailable;
        data.gpu_watts = 50.0;
        let t4 = build_workload_tile_metrics(&data, 124.0, false, muted);
        assert_eq!(t4[0].label, "CPU");
        assert_eq!(t4[1].label, "GPU");
        assert_eq!(t4[1].util_text, "— · 50 W");
        assert_eq!(t4[1].meter_ratio, 0.0);

        // Pre-tick default HudRenderData defaults gpu_util_source to Unavailable (never claiming Nvml 0%)
        let pre_tick = HudRenderData {
            scene: HudSceneKind::Game,
            ..Default::default()
        };
        assert_eq!(pre_tick.gpu_util_source, GpuUtilSource::Unavailable);
        let t5 = build_workload_tile_metrics(&pre_tick, 124.0, false, muted);
        assert_eq!(t5[0].util_text, "— · 0 W");

        // DRM GPU utilization renders real percentage (including genuine 0% idle), never "—"
        let drm_idle = HudRenderData {
            scene: HudSceneKind::Game,
            gpu_util_pct: 0.0,
            gpu_util_source: GpuUtilSource::Drm,
            gpu_watts: 12.0,
            gpu_temp_c: 45.0,
            gpu_temp_source: GpuTempSource::Hwmon,
            ..Default::default()
        };
        let t6 = build_workload_tile_metrics(&drm_idle, 124.0, false, muted);
        assert_eq!(t6[0].util_text, "0% · 12 W");
        assert_eq!(t6[0].temp_text, "45°C");
    }

    #[test]
    fn hud_cpu_temp_distinguishes_acpi_fallback_and_aging_shm() {
        let muted = 0xFFB6C6D9;

        // ACPI fallback is NEVER rendered as plain package temp; requires >= 132 DIP for "ACPI ..."
        let (acpi_wide, color_wide) = format_hud_temp_display(
            48.0,
            true,
            CpuTempSource::AcpiZone,
            None,
            GpuTempSource::None,
            132.0,
            false,
            muted,
        );
        assert_eq!(acpi_wide, "ACPI 48°C");
        assert_eq!(color_wide, muted);

        // At default 412 DIP HUD width (tw ~124.7 DIP), compact "~48°C" avoids ellipsis truncation
        let (acpi_default, color_default) = format_hud_temp_display(
            48.0,
            true,
            CpuTempSource::AcpiZone,
            None,
            GpuTempSource::None,
            124.0,
            false,
            muted,
        );
        assert_eq!(acpi_default, "~48°C");
        assert_eq!(color_default, muted);

        // Aging SHM (>= 4000ms, aligned with thermal::SHM_WARN_AGE_MS) keeps exact {:.0}°C with muted color
        let (aging_text, aging_color) = format_hud_temp_display(
            72.0,
            true,
            CpuTempSource::ShmIntelMsr,
            Some(4_000),
            GpuTempSource::None,
            124.0,
            false,
            muted,
        );
        assert_eq!(aging_text, "72°C");
        assert_eq!(aging_color, muted);

        // Fresh SHM (< 4000ms, including observed 3360ms EcoQoS delay) uses normal thermal color
        let (fresh_text, fresh_color) = format_hud_temp_display(
            72.0,
            true,
            CpuTempSource::ShmIntelMsr,
            Some(3_360),
            GpuTempSource::None,
            124.0,
            false,
            muted,
        );
        assert_eq!(fresh_text, "72°C");
        assert_eq!(fresh_color, thermal_color_argb(72.0, false));
    }
}
