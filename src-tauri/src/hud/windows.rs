//! Native Win32 + GDI+ Layered Floating HUD (`UpdateLayeredWindow`).
//! Runs on its own dedicated native Win32 thread with ZERO WebView2 / Chromium overhead!
//!
//! Features:
//! - Context-adaptive UI layouts tailored to Standard, Game Mode, Render/Heavy, and Cinema Video.
//! - Smooth 60 FPS Dynamic Island-style Auto-Boost & mode-switch notifications (click-through
//!   stays enabled during notifications so mouse clicks always pass cleanly into games).
//! - 60 FPS animated transitions (height morph, accent color cross-fade, subtle slide, sheen)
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

use super::scene::{
    banner_envelope, ease_out_cubic, lerp_argb, lerp_f32, thermal_color_argb, with_alpha,
    HudBannerNotice, HudSceneKind,
};
use super::{HudEvent, HudRenderData};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetDeviceCaps, ReleaseDC,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, GdiFlush, HBITMAP, HDC, HGDIOBJ, LOGPIXELSX,
};
use windows::Win32::Graphics::GdiPlus::{
    CombineModeReplace, FillModeAlternate, FontStyleBold, FontStyleRegular, GdipAddPathArc,
    GdipClosePathFigure, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreateFromHDC,
    GdipCreateLineBrush, GdipCreateLineBrushFromRect, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDrawEllipse, GdipDrawLine, GdipDrawPath, GdipDrawString,
    GdipFillEllipse, GdipFillPath, GdipFillPolygon, GdipFillRectangle, GdipGraphicsClear,
    GdipResetClip, GdipScaleWorldTransform, GdipSetClipPath, GdipSetSmoothingMode,
    GdipSetStringFormatAlign, GdipSetStringFormatFlags, GdipSetStringFormatLineAlign,
    GdipSetStringFormatTrimming, GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpBrush, GpFont, GpFontFamily, GpGraphics, GpLineGradient, GpPath, GpPen,
    GpSolidFill, GpStringFormat, LinearGradientModeHorizontal, LinearGradientModeVertical,
    MatrixOrderPrepend, Ok as GdipOk, PointF, RectF, SmoothingModeAntiAlias, StringAlignmentCenter,
    StringAlignmentFar, StringAlignmentNear, StringFormatFlagsNoWrap,
    StringTrimmingEllipsisCharacter, TextRenderingHintAntiAliasGridFit, UnitPixel,
    WrapModeTileFlipXY,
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
    UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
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
    pub fn spawn<F>(initial: HudRenderData, on_event: F) -> Self
    where
        F: Fn(HudEvent) + Send + Sync + 'static,
    {
        let shared = Arc::new(Mutex::new(initial));
        let hwnd_arc = Arc::new(Mutex::new(0isize));

        let shared_t = shared.clone();
        let hwnd_t = hwnd_arc.clone();
        let cb: Arc<dyn Fn(HudEvent) + Send + Sync> = Arc::new(on_event);

        thread::spawn(move || {
            run_hud_thread(shared_t, hwnd_t, cb);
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
    anim_timer_running: bool,
    last_anim_tick: Instant,
    cur_height_dip: f32,
    cur_opacity: f32,
    cur_accent: u32,
    cur_accent2: u32,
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
            anim_timer_running: false,
            last_anim_tick: now,
            cur_height_dip: h_dip as f32,
            cur_opacity: init.idle_opacity.clamp(0.15, 0.75) as f32,
            cur_accent: init.scene.accent_argb(init.mode_accent_argb),
            cur_accent2: init.scene.secondary_accent_argb(init.mode_accent_argb),
            last_scene: init.scene,
            scene_transition_started: None,
            last_banner_seq: init.banner.as_ref().map(|b| b.seq).unwrap_or(0),
            active_banner: None,
            banner_started: None,
        }
    }

    fn mascot_should_animate(&self, data: &HudRenderData, now: Instant) -> bool {
        if !data.visible || !self.client_animations {
            return false;
        }
        self.awake
            || self.dragging
            || self.banner_metrics(now).is_some()
            || self.needs_animation(data, now)
    }

    unsafe fn sync_mascot(&mut self, hwnd: HWND, data: &HudRenderData, now: Instant) {
        let frame_ms = if self.mascot_should_animate(data, now) {
            data.mascot.frame_ms()
        } else {
            0
        };
        let changed = self.mascot.set(data.mascot.row(), frame_ms, now);
        if self.mascot_timer_running && (changed || frame_ms == 0) {
            let _ = KillTimer(hwnd, TIMER_MASCOT);
            self.mascot_timer_running = false;
        }
        if frame_ms != 0 && !self.mascot_timer_running {
            self.mascot_timer_running = SetTimer(hwnd, TIMER_MASCOT, frame_ms as u32, None) != 0;
        }
    }

    fn banner_metrics(&self, now: Instant) -> Option<(f32, f32, f32, f32, HudBannerNotice)> {
        let banner = self.active_banner.as_ref()?;
        let started = self.banner_started?;
        let elapsed_ms = now.saturating_duration_since(started).as_millis() as u32;
        if elapsed_ms >= banner.duration_ms {
            return None;
        }
        let (hf, alpha, rem, shimmer) = banner_envelope(elapsed_ms, banner.duration_ms);
        Some((hf, alpha, rem, shimmer, banner.clone()))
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
            .map(|(hf, _, _, _, _)| (BANNER_FULL_H_DIP * hf).max(0.0))
            .unwrap_or(0.0);
        base + extra
    }

    fn target_accents(&self, data: &HudRenderData, now: Instant) -> (u32, u32) {
        if let Some((_, _, _, _, b)) = self.banner_metrics(now) {
            return (b.accent_argb, b.secondary_argb);
        }
        (
            data.scene.accent_argb(data.mode_accent_argb),
            data.scene.secondary_accent_argb(data.mode_accent_argb),
        )
    }

    fn needs_animation(&self, data: &HudRenderData, now: Instant) -> bool {
        if self.banner_metrics(now).is_some() {
            return true;
        }
        if let Some(started) = self.scene_transition_started {
            if (now.saturating_duration_since(started).as_millis() as f32) < SCENE_TRANSITION_MS {
                return true;
            }
        }
        let target_h = self.target_height_dip(data, now);
        if (self.cur_height_dip - target_h).abs() > 0.35 {
            return true;
        }
        let target_op = self.target_opacity(data, false);
        if (self.cur_opacity - target_op).abs() > 0.006 {
            return true;
        }
        let (ta1, ta2) = self.target_accents(data, now);
        if self.cur_accent != ta1 || self.cur_accent2 != ta2 {
            return true;
        }
        false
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

        let (ta1, ta2) = self.target_accents(data, now);
        let col_alpha = (1.0 - (-dt * 14.0).exp()).clamp(0.08, 1.0);
        self.cur_accent = if color_close(self.cur_accent, ta1) {
            ta1
        } else {
            lerp_argb(self.cur_accent, ta1, col_alpha)
        };
        self.cur_accent2 = if color_close(self.cur_accent2, ta2) {
            ta2
        } else {
            lerp_argb(self.cur_accent2, ta2, col_alpha)
        };
    }
}

fn color_close(a: u32, b: u32) -> bool {
    let d = |shift: u32| -> i32 { (((a >> shift) & 0xFF) as i32 - ((b >> shift) & 0xFF) as i32).abs() };
    d(24) <= 2 && d(16) <= 2 && d(8) <= 2 && d(0) <= 2
}

unsafe fn sync_anim_timer(hwnd: HWND, st: &mut HudWndState, data: &HudRenderData) {
    let now = Instant::now();
    let want = data.visible && st.needs_animation(data, now);
    if want && !st.anim_timer_running {
        st.last_anim_tick = now;
        SetTimer(hwnd, TIMER_ANIM, 16, None);
        st.anim_timer_running = true;
    } else if !want && st.anim_timer_running {
        let _ = KillTimer(hwnd, TIMER_ANIM);
        st.anim_timer_running = false;
    }
}

fn run_hud_thread(
    shared: Arc<Mutex<HudRenderData>>,
    hwnd_out: Arc<Mutex<isize>>,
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

        let state = Box::new(HudWndState::new(shared, on_event, &init, scale, x, y));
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

        let _ = RegisterHotKey(hwnd, HOTKEY_TOGGLE_HUD, MOD_CONTROL | MOD_SHIFT, b'W' as u32);
        SetTimer(hwnd, TIMER_ALT_POLL, 60, None);
        SetTimer(hwnd, TIMER_TOPMOST, 3000, None);

        if init.visible {
            render_hud(hwnd, &mut *state_ptr);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_HUD);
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
                if !st.anim_timer_running {
                    st.step_animations(&data, now);
                }
                render_hud(hwnd, st);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                sync_anim_timer(hwnd, st, &data);
            } else {
                st.sync_mascot(hwnd, &data, now);
                st.surface = None;
                if st.anim_timer_running {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    st.anim_timer_running = false;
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
                render_hud(hwnd, st);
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
                    if st.mascot_timer_running && !st.anim_timer_running {
                        if let Some(surface) = st.surface.as_mut() {
                            surface.draw_mascot(&st.mascot, Instant::now());
                            surface.present(hwnd, st.x, st.y, st.cur_opacity);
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

fn fmt_watts_vi(w: f64) -> String {
    format!("{:.1} W", w.max(0.0)).replace('.', ",")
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
// GDI+ Drawing Primitives (Glass, Gradients, Custom Vector Icons, Ellipsis Text)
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

        let fam_ui = create_family("Segoe UI", "Segoe UI Variable Text");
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
            watts: mk(fam_mono, 15.5, true),
            num: mk(fam_mono, 13.0, true),
            tile_val: mk(fam_mono, 11.6, true),
            sub: mk(fam_ui, 9.8, false),
            row: mk(fam_ui, 11.0, false),
            row_bold: mk(fam_mono, 11.2, true),
            badge: mk(fam_ui, 9.3, true),
            banner_title: mk(fam_ui, 11.5, true),
            tiny: mk(fam_ui, 10.0, false),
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

unsafe fn create_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    let mut path: *mut GpPath = null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
    let safe_w = w.max(1.0);
    let safe_h = h.max(1.0);
    let r = r.min(safe_w * 0.5).min(safe_h * 0.5).max(0.5);
    let d = r * 2.0;
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + safe_w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + safe_w - d, y + safe_h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + safe_h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    path
}

unsafe fn fill_rounded_rect(g: *mut GpGraphics, x: f32, y: f32, w: f32, h: f32, r: f32, argb: u32) {
    if w <= 0.5 || h <= 0.5 {
        return;
    }
    let path = create_rounded_rect_path(x, y, w, h, r);
    let mut br: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(argb, &mut br);
    GdipFillPath(g, br as *mut GpBrush, path);
    GdipDeleteBrush(br as *mut GpBrush);
    GdipDeletePath(path);
}

unsafe fn stroke_rounded_rect(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    argb: u32,
    width: f32,
) {
    if w <= 0.5 || h <= 0.5 {
        return;
    }
    let path = create_rounded_rect_path(x, y, w, h, r);
    let mut pen: *mut GpPen = null_mut();
    GdipCreatePen1(argb, width, UnitPixel, &mut pen);
    GdipDrawPath(g, pen, path);
    GdipDeletePen(pen);
    GdipDeletePath(path);
}

unsafe fn fill_rounded_gradient_h(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    c1: u32,
    c2: u32,
) {
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let path = create_rounded_rect_path(x, y, w, h, r);
    let rect = RectF { X: x, Y: y, Width: w, Height: h };
    let mut br: *mut GpLineGradient = null_mut();
    GdipCreateLineBrushFromRect(
        &rect,
        c1,
        c2,
        LinearGradientModeHorizontal,
        WrapModeTileFlipXY,
        &mut br,
    );
    GdipFillPath(g, br as *mut GpBrush, path);
    GdipDeleteBrush(br as *mut GpBrush);
    GdipDeletePath(path);
}

unsafe fn fill_rounded_gradient_v(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    c1: u32,
    c2: u32,
) {
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let path = create_rounded_rect_path(x, y, w, h, r);
    let rect = RectF { X: x, Y: y, Width: w, Height: h };
    let mut br: *mut GpLineGradient = null_mut();
    GdipCreateLineBrushFromRect(
        &rect,
        c1,
        c2,
        LinearGradientModeVertical,
        WrapModeTileFlipXY,
        &mut br,
    );
    GdipFillPath(g, br as *mut GpBrush, path);
    GdipDeleteBrush(br as *mut GpBrush);
    GdipDeletePath(path);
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
    draw_text_aligned(g, text, font, argb, rect, if right_align { 2 } else { 0 }, false);
}

unsafe fn draw_grip_dots(g: *mut GpGraphics, x: f32, y: f32, active: bool, light: bool, accent: u32) {
    let col = if active {
        accent
    } else if light {
        0x3C000000
    } else {
        0x44FFFFFF
    };
    let mut br: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(col, &mut br);
    for r in 0..3 {
        for c in 0..2 {
            GdipFillEllipse(
                g,
                br as *mut GpBrush,
                x + (c as f32) * 3.8,
                y + (r as f32) * 4.3,
                2.0,
                2.0,
            );
        }
    }
    GdipDeleteBrush(br as *mut GpBrush);
}

/// Vector icon glyph centered at `(cx, cy)` inside size `s` (e.g. 16 DIP).
unsafe fn draw_scene_glyph(
    g: *mut GpGraphics,
    scene: HudSceneKind,
    cx: f32,
    cy: f32,
    s: f32,
    col: u32,
) {
    let u = s / 16.0;
    match scene {
        HudSceneKind::Game => {
            // Sleek Gamepad silhouette: rounded pill body + left D-pad cross + 2 right action buttons
            let body = create_rounded_rect_path(cx - 6.8 * u, cy - 3.8 * u, 13.6 * u, 7.6 * u, 3.6 * u);
            let mut pen: *mut GpPen = null_mut();
            GdipCreatePen1(col, 1.55 * u, UnitPixel, &mut pen);
            GdipDrawPath(g, pen, body);
            GdipDeletePath(body);
            // D-pad cross on left
            GdipDrawLine(g, pen, cx - 4.4 * u, cy, cx - 1.8 * u, cy);
            GdipDrawLine(g, pen, cx - 3.1 * u, cy - 1.3 * u, cx - 3.1 * u, cy + 1.3 * u);
            GdipDeletePen(pen);
            // Action dots on right
            let mut br: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(col, &mut br);
            GdipFillEllipse(g, br as *mut GpBrush, cx + 1.6 * u, cy - 1.7 * u, 1.7 * u, 1.7 * u);
            GdipFillEllipse(g, br as *mut GpBrush, cx + 3.4 * u, cy + 0.1 * u, 1.7 * u, 1.7 * u);
            GdipDeleteBrush(br as *mut GpBrush);
        }
        HudSceneKind::Render => {
            // Precision 4-point Studio Spark + subtle outer ring arc
            let pts = [
                PointF { X: cx, Y: cy - 6.2 * u },
                PointF { X: cx + 1.8 * u, Y: cy - 1.8 * u },
                PointF { X: cx + 6.2 * u, Y: cy },
                PointF { X: cx + 1.8 * u, Y: cy + 1.8 * u },
                PointF { X: cx, Y: cy + 6.2 * u },
                PointF { X: cx - 1.8 * u, Y: cy + 1.8 * u },
                PointF { X: cx - 6.2 * u, Y: cy },
                PointF { X: cx - 1.8 * u, Y: cy - 1.8 * u },
            ];
            let mut br: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(col, &mut br);
            GdipFillPolygon(g, br as *mut GpBrush, pts.as_ptr(), pts.len() as i32, FillModeAlternate);
            GdipDeleteBrush(br as *mut GpBrush);
        }
        HudSceneKind::Video => {
            // Crisp Play triangle
            let pts = [
                PointF { X: cx - 3.2 * u, Y: cy - 5.0 * u },
                PointF { X: cx + 5.2 * u, Y: cy },
                PointF { X: cx - 3.2 * u, Y: cy + 5.0 * u },
            ];
            let mut br: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(col, &mut br);
            GdipFillPolygon(g, br as *mut GpBrush, pts.as_ptr(), pts.len() as i32, FillModeAlternate);
            GdipDeleteBrush(br as *mut GpBrush);
        }
        HudSceneKind::Standard => {
            // Crisp WattPulse Lightning Bolt
            let pts = [
                PointF { X: cx + 1.2 * u, Y: cy - 6.2 * u },
                PointF { X: cx - 4.5 * u, Y: cy + 1.0 * u },
                PointF { X: cx - 0.3 * u, Y: cy + 1.0 * u },
                PointF { X: cx - 1.4 * u, Y: cy + 6.4 * u },
                PointF { X: cx + 4.5 * u, Y: cy - 0.8 * u },
                PointF { X: cx + 0.3 * u, Y: cy - 0.8 * u },
            ];
            let mut br: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(col, &mut br);
            GdipFillPolygon(g, br as *mut GpBrush, pts.as_ptr(), pts.len() as i32, FillModeAlternate);
            GdipDeleteBrush(br as *mut GpBrush);
        }
    }
}

unsafe fn draw_micro_actions_vertical(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    y_top: f32,
    expanded: bool,
    awake: bool,
    light: bool,
    icon_col: u32,
) {
    let w = st.w_dip;
    let btn_x = w - 26;
    let yt = y_top.round() as i32;
    st.open_btn_rect = RECT { left: btn_x - 3, top: yt, right: w - 6, bottom: yt + 19 };
    st.expand_btn_rect = RECT { left: btn_x - 3, top: yt + 20, right: w - 6, bottom: yt + 39 };

    if awake {
        let pill_bg = if light { 0x14000000 } else { 0x16FFFFFF };
        fill_rounded_rect(g, (btn_x - 1) as f32, y_top + 1.0, 17.0, 16.0, 5.0, pill_bg);
        fill_rounded_rect(g, (btn_x - 1) as f32, y_top + 21.0, 17.0, 16.0, 5.0, pill_bg);
    }

    let mut pen: *mut GpPen = null_mut();
    GdipCreatePen1(icon_col, 1.45, UnitPixel, &mut pen);
    let bx = (btn_x as f32) + 3.5;
    // Diagonal open arrow
    GdipDrawLine(g, pen, bx, y_top + 12.5, bx + 7.2, y_top + 5.3);
    GdipDrawLine(g, pen, bx + 2.8, y_top + 5.3, bx + 7.2, y_top + 5.3);
    GdipDrawLine(g, pen, bx + 7.2, y_top + 5.3, bx + 7.2, y_top + 9.7);
    // Expand / Collapse chevron
    let cy = y_top + 29.0;
    if expanded {
        GdipDrawLine(g, pen, bx, cy + 2.0, bx + 3.8, cy - 2.0);
        GdipDrawLine(g, pen, bx + 3.8, cy - 2.0, bx + 7.6, cy + 2.0);
    } else {
        GdipDrawLine(g, pen, bx, cy - 2.0, bx + 3.8, cy + 2.0);
        GdipDrawLine(g, pen, bx + 3.8, cy + 2.0, bx + 7.6, cy - 2.0);
    }
    GdipDeletePen(pen);
}

unsafe fn draw_micro_actions_horizontal(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    y_top: f32,
    expanded: bool,
    awake: bool,
    light: bool,
    icon_col: u32,
) {
    let w = st.w_dip;
    let yt = y_top.round() as i32;
    let exp_x = w - 28;
    let open_x = w - 48;
    st.open_btn_rect = RECT { left: open_x - 2, top: yt - 1, right: open_x + 17, bottom: yt + 19 };
    st.expand_btn_rect = RECT { left: exp_x - 2, top: yt - 1, right: exp_x + 17, bottom: yt + 19 };

    let pill_bg = if awake {
        if light { 0x16000000 } else { 0x1CFFFFFF }
    } else if light {
        0x0A000000
    } else {
        0x0EFFFFFF
    };
    fill_rounded_rect(g, open_x as f32, y_top, 17.0, 17.0, 5.5, pill_bg);
    fill_rounded_rect(g, exp_x as f32, y_top, 17.0, 17.0, 5.5, pill_bg);

    let mut pen: *mut GpPen = null_mut();
    GdipCreatePen1(icon_col, 1.45, UnitPixel, &mut pen);
    // Open arrow
    let ox = (open_x as f32) + 4.8;
    GdipDrawLine(g, pen, ox, y_top + 11.8, ox + 6.8, y_top + 5.0);
    GdipDrawLine(g, pen, ox + 2.5, y_top + 5.0, ox + 6.8, y_top + 5.0);
    GdipDrawLine(g, pen, ox + 6.8, y_top + 5.0, ox + 6.8, y_top + 9.3);
    // Chevron
    let ex = (exp_x as f32) + 4.6;
    let cy = y_top + 8.6;
    if expanded {
        GdipDrawLine(g, pen, ex, cy + 1.9, ex + 3.8, cy - 1.9);
        GdipDrawLine(g, pen, ex + 3.8, cy - 1.9, ex + 7.6, cy + 1.9);
    } else {
        GdipDrawLine(g, pen, ex, cy - 1.9, ex + 3.8, cy + 1.9);
        GdipDrawLine(g, pen, ex + 3.8, cy + 1.9, ex + 7.6, cy - 1.9);
    }
    GdipDeletePen(pen);
}

unsafe fn draw_progress_bar(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pct: f64,
    c1: u32,
    c2: u32,
    light: bool,
) {
    let track = if light { 0x1A000000 } else { 0x20FFFFFF };
    fill_rounded_rect(g, x, y, w, h, h * 0.5, track);
    let frac = (pct / 100.0).clamp(0.0, 1.0) as f32;
    let fw = (w * frac).max(if pct > 0.5 { h } else { 0.0 });
    if fw >= 1.5 {
        fill_rounded_gradient_h(g, x, y, fw, h, h * 0.5, c1, c2);
    }
}

/// Renders the animated iOS Dynamic Island / Game Mode notification banner at the top of the HUD.
unsafe fn draw_dynamic_island_banner(
    g: *mut GpGraphics,
    w: f32,
    pad: f32,
    banner_h: f32,
    content_alpha: f32,
    remaining_ratio: f32,
    shimmer_pos: f32,
    banner: &HudBannerNotice,
    light: bool,
    fonts: &HudFonts,
) {
    let bh = (banner_h - 6.0).clamp(10.0, BANNER_FULL_H_DIP - 6.0);
    let bx = pad + 8.0;
    let by = pad + 7.0;
    let bw = w - (pad + 8.0) * 2.0;
    let a = content_alpha.clamp(0.0, 1.0);
    let scale_alpha = |base: u8| -> u8 { ((base as f32) * a).round().clamp(0.0, 255.0) as u8 };

    let bg1 = with_alpha(banner.accent_argb, scale_alpha(if light { 34 } else { 52 }));
    let bg2 = with_alpha(banner.secondary_argb, scale_alpha(if light { 18 } else { 22 }));
    let border = with_alpha(banner.accent_argb, scale_alpha(if light { 125 } else { 145 }));

    let cap_path = create_rounded_rect_path(bx, by, bw, bh, 13.0);
    fill_rounded_gradient_h(g, bx, by, bw, bh, 13.0, bg1, bg2);

    // Clip shimmer + bottom progress bar strictly inside the capsule
    GdipSetClipPath(g, cap_path, CombineModeReplace);

    // Sweeping specular shimmer ribbon on banner entrance
    if (0.0..=1.0).contains(&shimmer_pos) && a > 0.3 {
        let sx = bx - 50.0 + (bw + 100.0) * shimmer_pos;
        let sheen_col = with_alpha(0x00FFFFFF, scale_alpha(if light { 90 } else { 42 }));
        let p1 = PointF { X: sx - 28.0, Y: by };
        let p2 = PointF { X: sx + 28.0, Y: by + bh };
        let mut sbr: *mut GpLineGradient = null_mut();
        GdipCreateLineBrush(&p1, &p2, 0x00FFFFFF, sheen_col, WrapModeTileFlipXY, &mut sbr);
        GdipFillRectangle(g, sbr as *mut GpBrush, sx - 28.0, by, 56.0, bh);
        GdipDeleteBrush(sbr as *mut GpBrush);
    }

    // Countdown progress hairline along bottom edge of capsule
    let prog_w = (bw * remaining_ratio.clamp(0.0, 1.0)).max(0.0);
    if prog_w > 2.0 {
        let pc1 = with_alpha(banner.accent_argb, scale_alpha(230));
        let pc2 = with_alpha(banner.secondary_argb, scale_alpha(230));
        fill_rounded_gradient_h(g, bx, by + bh - 2.2, prog_w, 2.2, 1.0, pc1, pc2);
    }

    if bh >= 28.0 && a > 0.12 {
        // Icon badge on left with soft halo ring
        let ix = bx + 9.0;
        let iy = by + (bh - 28.0) * 0.5 - 0.5;
        let halo_col = with_alpha(banner.accent_argb, scale_alpha(64));
        let mut hpen: *mut GpPen = null_mut();
        GdipCreatePen1(halo_col, 1.4, UnitPixel, &mut hpen);
        GdipDrawEllipse(g, hpen, ix - 2.0, iy - 2.0, 32.0, 32.0);
        GdipDeletePen(hpen);

        fill_rounded_gradient_h(
            g,
            ix,
            iy,
            28.0,
            28.0,
            9.0,
            with_alpha(banner.accent_argb, scale_alpha(235)),
            with_alpha(banner.secondary_argb, scale_alpha(235)),
        );
        draw_scene_glyph(
            g,
            banner.scene,
            ix + 14.0,
            iy + 14.0,
            15.0,
            with_alpha(0x00FFFFFF, scale_alpha(255)),
        );

        // Text column
        let tx = ix + 37.0;
        let avail_w = (bx + bw - 10.0 - tx).max(60.0);
        let badge_w = ((banner.badge.chars().count() as f32) * 6.3 + 18.0).clamp(58.0, 132.0);

        // Badge capsule
        let pill_bg = with_alpha(banner.accent_argb, scale_alpha(if light { 42 } else { 58 }));
        let pill_txt = with_alpha(
            if light { 0x00111114 } else { 0x00FFFFFF },
            scale_alpha(248),
        );
        fill_rounded_rect(g, tx, by + 7.5, badge_w, 16.0, 8.0, pill_bg);
        stroke_rounded_rect(
            g,
            tx,
            by + 7.5,
            badge_w,
            16.0,
            8.0,
            with_alpha(banner.accent_argb, scale_alpha(130)),
            0.9,
        );
        draw_text_aligned(
            g,
            &banner.badge,
            fonts.badge,
            pill_txt,
            RectF { X: tx, Y: by + 7.5, Width: badge_w, Height: 16.0 },
            1,
            true,
        );

        // Title right next to badge
        let title_x = tx + badge_w + 6.0;
        let title_w = (bx + bw - 10.0 - title_x).max(0.0);
        if title_w > 24.0 {
            let tcol = with_alpha(
                if light { 0x00111114 } else { 0x00F8FAFC },
                scale_alpha(252),
            );
            draw_text_aligned(
                g,
                &banner.title,
                fonts.banner_title,
                tcol,
                RectF { X: title_x, Y: by + 7.0, Width: title_w, Height: 17.0 },
                0,
                true,
            );
        }

        // Subtitle below
        let scol = with_alpha(
            if light { 0x00464852 } else { 0x00CBD5E1 },
            scale_alpha(235),
        );
        draw_text(
            g,
            &banner.subtitle,
            fonts.tiny,
            scol,
            RectF { X: tx, Y: by + 27.5, Width: avail_w, Height: 14.5 },
            false,
        );
    }

    GdipResetClip(g);
    stroke_rounded_rect(g, bx, by, bw, bh, 13.0, border, 1.0);
    GdipDeletePath(cap_path);
}

// ============================================================================
// Scene Body Renderers
// ============================================================================

struct Palette {
    light: bool,
    text_primary: u32,
    text_sec: u32,
    text_muted: u32,
    divider: u32,
    tile_bg: u32,
    tile_border: u32,
    accent: u32,
    accent2: u32,
}

unsafe fn render_standard_body(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y0: f32,
) {
    let w = st.w_dip as f32;
    let active_ui = st.awake || st.dragging;

    draw_grip_dots(g, 13.0, y0 + 16.0, active_ui, pal.light, pal.accent);

    let usable_right = w - 34.0;
    let col1_x = mascot::RIGHT + 4.0;
    let col3_w = (w * 0.215).clamp(74.0, 114.0);
    let col2_w = (w * 0.2).clamp(68.0, 102.0);
    let col3_x = usable_right - col3_w;
    let col2_x = col3_x - col2_w - 8.0;
    let col1_w = col2_x - col1_x - 8.0;

    draw_text(
        g,
        &fmt_watts_vi(data.wall_watts),
        if col1_w < 76.0 { fonts.num } else { fonts.watts },
        pal.text_primary,
        RectF { X: col1_x, Y: y0 + 10.0, Width: col1_w, Height: 20.0 },
        false,
    );
    let sub_mode = if data.mode_label.is_empty() {
        "Công suất".to_string()
    } else if col1_w < 144.0 {
        data.mode_label.clone()
    } else {
        format!("Công suất · {}", data.mode_label)
    };
    draw_text(
        g,
        &sub_mode,
        fonts.sub,
        pal.text_muted,
        RectF { X: col1_x, Y: y0 + 30.0, Width: col1_w, Height: 14.0 },
        false,
    );

    let mut div_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(pal.divider, &mut div_b);
    GdipFillRectangle(g, div_b as *mut GpBrush, col2_x - 4.0, y0 + 13.0, 1.0, 26.0);
    GdipFillRectangle(g, div_b as *mut GpBrush, col3_x - 4.0, y0 + 13.0, 1.0, 26.0);

    draw_text(
        g,
        &fmt_kwh_vi(data.today_kwh, false),
        fonts.num,
        if pal.light { 0xFF0284C7 } else { 0xFF38BDF8 },
        RectF { X: col2_x, Y: y0 + 12.0, Width: col2_w, Height: 18.0 },
        true,
    );
    draw_text(
        g,
        "Hôm nay",
        fonts.sub,
        pal.text_muted,
        RectF { X: col2_x, Y: y0 + 30.0, Width: col2_w, Height: 14.0 },
        true,
    );

    draw_text(
        g,
        &fmt_vnd_vi(data.today_vnd),
        fonts.num,
        if pal.light { 0xFF15803D } else { 0xFF30D158 },
        RectF { X: col3_x, Y: y0 + 12.0, Width: col3_w, Height: 18.0 },
        true,
    );
    draw_text(
        g,
        "Tiền hôm nay",
        fonts.sub,
        pal.text_muted,
        RectF { X: col3_x, Y: y0 + 30.0, Width: col3_w, Height: 14.0 },
        true,
    );

    draw_micro_actions_vertical(g, st, y0 + 6.0, data.expanded, active_ui, pal.light, pal.text_sec);

    // Row 2: Monthly Total + Mode Dot
    let y2 = y0 + 54.0;
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y2 - 4.0, w - 28.0, 1.0);
    let mut mode_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(pal.accent, &mut mode_b);
    GdipFillEllipse(g, mode_b as *mut GpBrush, 15.0, y2 + 5.5, 6.2, 6.2);
    GdipDeleteBrush(mode_b as *mut GpBrush);

    draw_text(
        g,
        &format!("Tổng {}", data.cycle_label),
        fonts.row,
        pal.text_sec,
        RectF { X: 26.0, Y: y2 + 0.5, Width: (w - 196.0).max(80.0), Height: 17.0 },
        false,
    );

    let month_color: u32 = match data.budget_status.as_str() {
        "exceeded" => if pal.light { 0xFFDC2626 } else { 0xFFFF453A },
        "warning" => if pal.light { 0xFFC26B00 } else { 0xFFFF9F0A },
        _ => if pal.light { 0xFF15803D } else { 0xFF30D158 },
    };
    let month_right = format!("{} · {}", fmt_kwh_vi(data.month_kwh, false), fmt_vnd_vi(data.month_vnd));
    draw_text(
        g,
        &month_right,
        fonts.row_bold,
        month_color,
        RectF { X: w - 186.0, Y: y2 + 1.0, Width: 172.0, Height: 17.0 },
        true,
    );

    // Row 3: Counterfactual Savings Strip with crisp status pill
    let y3 = y0 + 83.0;
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y3 - 4.0, w - 28.0, 1.0);

    let green = if pal.light { 0xFF15803D } else { 0xFF30D158 };
    let mut sb_dot: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(if data.saved_watts_now >= 0.5 { green } else { pal.text_muted }, &mut sb_dot);
    GdipFillEllipse(g, sb_dot as *mut GpBrush, 15.0, y3 + 6.0, 5.6, 5.6);
    GdipDeleteBrush(sb_dot as *mut GpBrush);

    draw_text(
        g,
        "Tiết kiệm",
        fonts.row,
        pal.text_sec,
        RectF { X: 25.0, Y: y3 + 1.0, Width: 56.0, Height: 16.0 },
        false,
    );

    if data.saved_watts_now >= 0.5 {
        let badge_txt = format!("-{:.0}W", data.saved_watts_now);
        fill_rounded_rect(g, 83.0, y3 + 1.0, 44.0, 16.0, 8.0, with_alpha(green, if pal.light { 34 } else { 42 }));
        draw_text_aligned(
            g,
            &badge_txt,
            fonts.badge,
            green,
            RectF { X: 83.0, Y: y3 + 1.0, Width: 44.0, Height: 16.0 },
            1,
            true,
        );
    } else {
        let lbl = if data.auto_boost_active { "Auto-Boost" } else { data.mode_label.as_str() };
        let pw = if data.auto_boost_active { 68.0 } else { 54.0 };
        fill_rounded_rect(g, 83.0, y3 + 1.0, pw, 16.0, 8.0, with_alpha(pal.accent, if pal.light { 26 } else { 36 }));
        draw_text_aligned(
            g,
            lbl,
            fonts.badge,
            pal.accent,
            RectF { X: 83.0, Y: y3 + 1.0, Width: pw, Height: 16.0 },
            1,
            true,
        );
    }

    let use_month_sav = data.month_saved_kwh > data.today_saved_kwh + 0.005;
    let disp_kwh = if use_month_sav { data.month_saved_kwh } else { data.today_saved_kwh };
    let disp_vnd = if use_month_sav { data.month_saved_vnd } else { data.today_saved_vnd };
    let sav_right = format!("{} · {}", fmt_kwh_vi(disp_kwh, true), fmt_vnd_vi(disp_vnd));
    draw_text(
        g,
        &sav_right,
        fonts.row_bold,
        green,
        RectF { X: w - 186.0, Y: y3 + 1.5, Width: 172.0, Height: 17.0 },
        true,
    );

    GdipDeleteBrush(div_b as *mut GpBrush);
}

unsafe fn render_game_body(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y0: f32,
) {
    let w = st.w_dip as f32;
    let active_ui = st.awake || st.dragging;

    // Header Row: Grip + mascot + GAME MODE pill + active name + spec + actions
    draw_grip_dots(g, 12.0, y0 + 10.0, active_ui, pal.light, pal.accent);

    let pill_x = mascot::RIGHT + 4.0;
    let pill_y = y0 + 7.5;
    let pill_w = if w < 380.0 { 64.0 } else { 70.0 };
    fill_rounded_gradient_h(g, pill_x, pill_y, pill_w, 19.5, 9.75, pal.accent, pal.accent2);
    draw_text_aligned(
        g,
        "GAME MODE",
        fonts.badge,
        0xFFFFFFFF,
        RectF { X: pill_x, Y: pill_y, Width: pill_w, Height: 19.5 },
        1,
        true,
    );

    draw_micro_actions_horizontal(g, st, y0 + 8.5, data.expanded, active_ui, pal.light, pal.text_sec);

    let spec_txt = if w >= 412.0 && data.refresh_hz >= 48 {
        format!("{} · {}Hz", data.power_plan_label, data.refresh_hz)
    } else if data.refresh_hz >= 48 {
        format!("{}Hz", data.refresh_hz)
    } else {
        data.power_plan_label.clone()
    };
    let spec_w = if w >= 412.0 {
        84.0
    } else if data.refresh_hz >= 48 {
        34.0
    } else {
        66.0
    };
    let spec_x = w - 54.0 - spec_w;
    draw_text_aligned(
        g,
        &spec_txt,
        fonts.sub,
        pal.text_muted,
        RectF { X: spec_x, Y: pill_y, Width: spec_w, Height: 19.0 },
        2,
        true,
    );

    let app_x = pill_x + pill_w + 6.0;
    let app_w = (spec_x - app_x - 6.0).max(40.0);
    let game_name = if !data.scene_app_name.is_empty() {
        data.scene_app_name.as_str()
    } else if !data.top_app_name.is_empty() {
        data.top_app_name.as_str()
    } else {
        "Đang chơi game"
    };
    draw_text_aligned(
        g,
        game_name,
        if w < 380.0 { fonts.row } else { fonts.banner_title },
        pal.text_primary,
        RectF { X: app_x, Y: pill_y, Width: app_w, Height: 19.0 },
        0,
        true,
    );

    // 3 Frosted Gaming Telemetry Cards: GPU | CPU | PC Power
    let tile_y = y0 + 37.0;
    let tile_h = 54.0f32;
    let gap = 6.0f32;
    let inner_w = w - 26.0;
    let tw = (inner_w - gap * 2.0) / 3.0;
    let tx0 = 13.0f32;
    let tx1 = tx0 + tw + gap;
    let tx2 = tx1 + tw + gap;

    let draw_tile_frame = |x: f32, accent_dot: u32| {
        fill_rounded_rect(g, x, tile_y, tw, tile_h, 10.5, pal.tile_bg);
        stroke_rounded_rect(g, x, tile_y, tw, tile_h, 10.5, pal.tile_border, 0.9);
        let mut db: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(accent_dot, &mut db);
        GdipFillEllipse(g, db as *mut GpBrush, x + 8.0, tile_y + 10.0, 5.2, 5.2);
        GdipDeleteBrush(db as *mut GpBrush);
    };

    // Card 1: GPU
    draw_tile_frame(tx0, pal.accent);
    draw_text(
        g,
        "GPU",
        fonts.badge,
        pal.text_sec,
        RectF { X: tx0 + 16.0, Y: tile_y + 6.5, Width: 34.0, Height: 13.0 },
        false,
    );
    let gpu_t_txt = if data.gpu_temp_c > 1.0 {
        format!("{:.0}°C", data.gpu_temp_c)
    } else {
        "—".into()
    };
    draw_text(
        g,
        &gpu_t_txt,
        fonts.badge,
        thermal_color_argb(data.gpu_temp_c, pal.light),
        RectF { X: tx0 + tw - 44.0, Y: tile_y + 6.5, Width: 36.0, Height: 13.0 },
        true,
    );
    let gpu_val = if tw >= 108.0 {
        format!("{:.0}% · {:.0}W", data.gpu_util_pct, data.gpu_watts)
    } else {
        format!("{:.0}% {:.0}W", data.gpu_util_pct, data.gpu_watts)
    };
    draw_text(
        g,
        &gpu_val,
        fonts.tile_val,
        pal.text_primary,
        RectF { X: tx0 + 8.0, Y: tile_y + 22.5, Width: tw - 16.0, Height: 16.0 },
        false,
    );
    draw_progress_bar(g, tx0 + 8.0, tile_y + 42.5, tw - 16.0, 3.8, data.gpu_util_pct, pal.accent, pal.accent2, pal.light);

    // Card 2: CPU
    let cpu_c1 = 0xFF0A84FFu32;
    let cpu_c2 = 0xFF38BDF8u32;
    draw_tile_frame(tx1, cpu_c1);
    draw_text(
        g,
        "CPU",
        fonts.badge,
        pal.text_sec,
        RectF { X: tx1 + 16.0, Y: tile_y + 6.5, Width: 34.0, Height: 13.0 },
        false,
    );
    let cpu_t_txt = if data.cpu_temp_c > 1.0 {
        format!("{:.0}°C", data.cpu_temp_c)
    } else {
        "—".into()
    };
    draw_text(
        g,
        &cpu_t_txt,
        fonts.badge,
        thermal_color_argb(data.cpu_temp_c, pal.light),
        RectF { X: tx1 + tw - 44.0, Y: tile_y + 6.5, Width: 36.0, Height: 13.0 },
        true,
    );
    let cpu_val = if tw >= 108.0 {
        format!("{:.0}% · {:.0}W", data.cpu_util_pct, data.cpu_watts)
    } else {
        format!("{:.0}% {:.0}W", data.cpu_util_pct, data.cpu_watts)
    };
    draw_text(
        g,
        &cpu_val,
        fonts.tile_val,
        pal.text_primary,
        RectF { X: tx1 + 8.0, Y: tile_y + 22.5, Width: tw - 16.0, Height: 16.0 },
        false,
    );
    draw_progress_bar(g, tx1 + 8.0, tile_y + 42.5, tw - 16.0, 3.8, data.cpu_util_pct, cpu_c1, cpu_c2, pal.light);

    // Card 3: Total PC Watts + Today VND
    let green = if pal.light { 0xFF15803D } else { 0xFF30D158 };
    draw_tile_frame(tx2, green);
    draw_text(
        g,
        "TỔNG PC",
        fonts.badge,
        pal.text_sec,
        RectF { X: tx2 + 16.0, Y: tile_y + 6.5, Width: tw - 22.0, Height: 13.0 },
        false,
    );
    draw_text(
        g,
        &fmt_watts_vi(data.wall_watts),
        fonts.num,
        pal.text_primary,
        RectF { X: tx2 + 8.0, Y: tile_y + 20.5, Width: tw - 16.0, Height: 18.0 },
        false,
    );
    draw_text(
        g,
        &fmt_vnd_vi(data.today_vnd),
        fonts.sub,
        green,
        RectF { X: tx2 + 8.0, Y: tile_y + 37.5, Width: tw - 16.0, Height: 13.0 },
        false,
    );

    // Compact Energy & Monthly Cost Footer
    let yf = y0 + 96.0;
    let mut div_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(pal.divider, &mut div_b);
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, yf - 3.0, w - 28.0, 1.0);
    GdipDeleteBrush(div_b as *mut GpBrush);

    let cyan = if pal.light { 0xFF0284C7 } else { 0xFF38BDF8 };
    let left_str = if w >= 390.0 {
        format!("Hôm nay {} · {}", fmt_kwh_vi(data.today_kwh, false), fmt_vnd_vi(data.today_vnd))
    } else {
        format!("Nay {} · {}", fmt_kwh_vi(data.today_kwh, false), fmt_vnd_vi(data.today_vnd))
    };
    draw_text(
        g,
        &left_str,
        fonts.tiny,
        cyan,
        RectF { X: 14.0, Y: yf + 4.0, Width: (w - 28.0) * 0.50, Height: 15.0 },
        false,
    );

    let month_color: u32 = match data.budget_status.as_str() {
        "exceeded" => if pal.light { 0xFFDC2626 } else { 0xFFFF453A },
        "warning" => if pal.light { 0xFFC26B00 } else { 0xFFFF9F0A },
        _ => green,
    };
    let right_str = format!(
        "{}: {} · {}",
        short_cycle_label(&data.cycle_label),
        fmt_kwh_vi(data.month_kwh, false),
        fmt_vnd_vi(data.month_vnd)
    );
    draw_text(
        g,
        &right_str,
        fonts.tiny,
        month_color,
        RectF { X: 14.0 + (w - 28.0) * 0.48, Y: yf + 4.0, Width: (w - 28.0) * 0.52, Height: 15.0 },
        true,
    );

    // Subtle secondary status line inside footer (RAM + Auto-Boost indicator)
    let ram_txt = if data.ram_total_gb > 0.5 {
        format!("RAM {:.1}/{:.0} GB", data.ram_used_gb, data.ram_total_gb).replace('.', ",")
    } else {
        "Hiệu năng tối đa".into()
    };
    draw_text(
        g,
        &ram_txt,
        fonts.sub,
        pal.text_muted,
        RectF { X: 14.0, Y: yf + 21.0, Width: (w - 28.0) * 0.50, Height: 13.5 },
        false,
    );
    let boost_tag = if data.auto_boost_active {
        match data.boost_reason.as_deref() {
            Some(r) if !r.is_empty() => format!("Auto-Boost · {r}"),
            _ => "Auto-Boost đang bật".to_string(),
        }
    } else if data.saved_watts_now >= 0.5 {
        format!("Tiết kiệm -{:.0}W", data.saved_watts_now)
    } else {
        format!("Chế độ {}", data.mode_label)
    };
    draw_text(
        g,
        &boost_tag,
        fonts.sub,
        pal.accent,
        RectF { X: 14.0 + (w - 28.0) * 0.50, Y: yf + 21.0, Width: (w - 28.0) * 0.50, Height: 13.5 },
        true,
    );
}

unsafe fn render_render_body(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y0: f32,
) {
    let w = st.w_dip as f32;
    let active_ui = st.awake || st.dragging;

    draw_grip_dots(g, 12.0, y0 + 10.0, active_ui, pal.light, pal.accent);

    let pill_x = mascot::RIGHT + 4.0;
    let pill_y = y0 + 7.5;
    let pill_w = 54.0f32;
    fill_rounded_gradient_h(g, pill_x, pill_y, pill_w, 19.5, 9.75, pal.accent, pal.accent2);
    draw_text_aligned(
        g,
        if data.mascot == super::HudMascot::Edit { "EDIT" } else { "RENDER" },
        fonts.badge,
        0xFFFFFFFF,
        RectF { X: pill_x, Y: pill_y, Width: pill_w, Height: 19.5 },
        1,
        true,
    );

    draw_micro_actions_horizontal(g, st, y0 + 8.5, data.expanded, active_ui, pal.light, pal.text_sec);

    let enc_chip = if data.gpu_encode_pct >= 10.0 {
        format!("ENC {:.0}%", data.gpu_encode_pct)
    } else {
        data.power_plan_label.clone()
    };
    let chip_w = if data.gpu_encode_pct >= 10.0 { 52.0 } else { 68.0 };
    let chip_x = w - 54.0 - chip_w;
    draw_text_aligned(
        g,
        &enc_chip,
        fonts.sub,
        pal.accent2,
        RectF { X: chip_x, Y: pill_y, Width: chip_w, Height: 19.0 },
        2,
        true,
    );

    let app_x = pill_x + pill_w + 6.0;
    let app_w = (chip_x - app_x - 6.0).max(40.0);
    let app_name = if !data.scene_app_name.is_empty() {
        data.scene_app_name.as_str()
    } else if !data.top_app_name.is_empty() {
        data.top_app_name.as_str()
    } else {
        "Tác vụ dựng hình nặng"
    };
    draw_text_aligned(
        g,
        app_name,
        if w < 380.0 { fonts.row } else { fonts.banner_title },
        pal.text_primary,
        RectF { X: app_x, Y: pill_y, Width: app_w, Height: 19.0 },
        0,
        true,
    );

    // 3 Workstation Telemetry Cards: CPU | GPU | RAM + PC Power
    let tile_y = y0 + 37.0;
    let tile_h = 56.0f32;
    let gap = 6.0f32;
    let inner_w = w - 26.0;
    let tw = (inner_w - gap * 2.0) / 3.0;
    let tx0 = 13.0f32;
    let tx1 = tx0 + tw + gap;
    let tx2 = tx1 + tw + gap;

    let draw_tile = |x: f32, dot: u32| {
        fill_rounded_rect(g, x, tile_y, tw, tile_h, 10.5, pal.tile_bg);
        stroke_rounded_rect(g, x, tile_y, tw, tile_h, 10.5, pal.tile_border, 0.9);
        let mut db: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(dot, &mut db);
        GdipFillEllipse(g, db as *mut GpBrush, x + 8.0, tile_y + 10.0, 5.2, 5.2);
        GdipDeleteBrush(db as *mut GpBrush);
    };

    // Card 1: CPU
    draw_tile(tx0, pal.accent);
    draw_text(
        g,
        "CPU",
        fonts.badge,
        pal.text_sec,
        RectF { X: tx0 + 16.0, Y: tile_y + 6.5, Width: 34.0, Height: 13.0 },
        false,
    );
    let cpu_t = if data.cpu_temp_c > 1.0 { format!("{:.0}°C", data.cpu_temp_c) } else { "—".into() };
    draw_text(
        g,
        &cpu_t,
        fonts.badge,
        thermal_color_argb(data.cpu_temp_c, pal.light),
        RectF { X: tx0 + tw - 44.0, Y: tile_y + 6.5, Width: 36.0, Height: 13.0 },
        true,
    );
    let cpu_val = if tw >= 108.0 {
        format!("{:.0}% · {:.0}W", data.cpu_util_pct, data.cpu_watts)
    } else {
        format!("{:.0}% {:.0}W", data.cpu_util_pct, data.cpu_watts)
    };
    draw_text(
        g,
        &cpu_val,
        fonts.tile_val,
        pal.text_primary,
        RectF { X: tx0 + 8.0, Y: tile_y + 23.0, Width: tw - 16.0, Height: 16.0 },
        false,
    );
    draw_progress_bar(g, tx0 + 8.0, tile_y + 44.0, tw - 16.0, 3.8, data.cpu_util_pct, pal.accent, 0xFF6366F1, pal.light);

    // Card 2: GPU
    draw_tile(tx1, pal.accent2);
    draw_text(
        g,
        "GPU",
        fonts.badge,
        pal.text_sec,
        RectF { X: tx1 + 16.0, Y: tile_y + 6.5, Width: 34.0, Height: 13.0 },
        false,
    );
    let gpu_t = if data.gpu_temp_c > 1.0 { format!("{:.0}°C", data.gpu_temp_c) } else { "—".into() };
    draw_text(
        g,
        &gpu_t,
        fonts.badge,
        thermal_color_argb(data.gpu_temp_c, pal.light),
        RectF { X: tx1 + tw - 44.0, Y: tile_y + 6.5, Width: 36.0, Height: 13.0 },
        true,
    );
    let gpu_val = if tw >= 108.0 {
        format!("{:.0}% · {:.0}W", data.gpu_util_pct, data.gpu_watts)
    } else {
        format!("{:.0}% {:.0}W", data.gpu_util_pct, data.gpu_watts)
    };
    draw_text(
        g,
        &gpu_val,
        fonts.tile_val,
        pal.text_primary,
        RectF { X: tx1 + 8.0, Y: tile_y + 23.0, Width: tw - 16.0, Height: 16.0 },
        false,
    );
    draw_progress_bar(g, tx1 + 8.0, tile_y + 44.0, tw - 16.0, 3.8, data.gpu_util_pct, pal.accent2, 0xFF0A84FF, pal.light);

    // Card 3: RAM + Total Wall Watts
    let green = if pal.light { 0xFF15803D } else { 0xFF30D158 };
    draw_tile(tx2, green);
    let ram_pct = if data.ram_total_gb > 0.5 {
        (data.ram_used_gb / data.ram_total_gb * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    draw_text(
        g,
        "RAM",
        fonts.badge,
        pal.text_sec,
        RectF { X: tx2 + 16.0, Y: tile_y + 6.5, Width: 30.0, Height: 13.0 },
        false,
    );
    let ram_short = if data.ram_total_gb > 0.5 {
        format!("{:.0}/{:.0}G", data.ram_used_gb, data.ram_total_gb)
    } else {
        "—".into()
    };
    draw_text(
        g,
        &ram_short,
        fonts.badge,
        pal.text_muted,
        RectF { X: tx2 + tw - 54.0, Y: tile_y + 6.5, Width: 46.0, Height: 13.0 },
        true,
    );
    draw_text(
        g,
        &fmt_watts_vi(data.wall_watts),
        fonts.num,
        pal.text_primary,
        RectF { X: tx2 + 8.0, Y: tile_y + 21.5, Width: tw - 16.0, Height: 17.5 },
        false,
    );
    draw_progress_bar(g, tx2 + 8.0, tile_y + 44.0, tw - 16.0, 3.8, ram_pct, green, pal.accent2, pal.light);

    // Cost & Session Strip
    let yf = y0 + 98.0;
    let mut div_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(pal.divider, &mut div_b);
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, yf - 3.0, w - 28.0, 1.0);
    GdipDeleteBrush(div_b as *mut GpBrush);

    let cyan = if pal.light { 0xFF0284C7 } else { 0xFF38BDF8 };
    draw_text(
        g,
        &format!("Hôm nay {} · {}", fmt_kwh_vi(data.today_kwh, false), fmt_vnd_vi(data.today_vnd)),
        fonts.tiny,
        cyan,
        RectF { X: 14.0, Y: yf + 4.0, Width: (w - 28.0) * 0.52, Height: 15.0 },
        false,
    );

    let month_color: u32 = match data.budget_status.as_str() {
        "exceeded" => if pal.light { 0xFFDC2626 } else { 0xFFFF453A },
        "warning" => if pal.light { 0xFFC26B00 } else { 0xFFFF9F0A },
        _ => green,
    };
    draw_text(
        g,
        &format!(
            "{}: {} · {}",
            short_cycle_label(&data.cycle_label),
            fmt_kwh_vi(data.month_kwh, false),
            fmt_vnd_vi(data.month_vnd)
        ),
        fonts.tiny,
        month_color,
        RectF { X: 14.0 + (w - 28.0) * 0.48, Y: yf + 4.0, Width: (w - 28.0) * 0.52, Height: 15.0 },
        true,
    );

    draw_text(
        g,
        "Workstation · Theo dõi tải & chi phí",
        fonts.sub,
        pal.text_muted,
        RectF { X: 14.0, Y: yf + 21.0, Width: (w - 28.0) * 0.62, Height: 13.5 },
        false,
    );
    let right_tag = if data.auto_boost_active {
        "Auto-Boost Render".to_string()
    } else {
        format!("Chế độ {}", data.mode_label)
    };
    draw_text(
        g,
        &right_tag,
        fonts.sub,
        pal.accent,
        RectF { X: 14.0 + (w - 28.0) * 0.60, Y: yf + 21.0, Width: (w - 28.0) * 0.40, Height: 13.5 },
        true,
    );
}

unsafe fn render_video_body(
    g: *mut GpGraphics,
    st: &mut HudWndState,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y0: f32,
) {
    let w = st.w_dip as f32;
    let active_ui = st.awake || st.dragging;

    draw_grip_dots(g, 13.0, y0 + 15.0, active_ui, pal.light, pal.accent);

    let usable_right = w - 34.0;
    let col1_x = mascot::RIGHT + 4.0;
    let col3_w = (w * 0.215).clamp(74.0, 114.0);
    let col2_w = (w * 0.2).clamp(68.0, 102.0);
    let col3_x = usable_right - col3_w;
    let col2_x = col3_x - col2_w - 8.0;
    let col1_w = col2_x - col1_x - 8.0;

    draw_text(
        g,
        &fmt_watts_vi(data.wall_watts),
        if col1_w < 76.0 { fonts.num } else { fonts.watts },
        pal.text_primary,
        RectF { X: col1_x, Y: y0 + 9.0, Width: col1_w, Height: 20.0 },
        false,
    );
    draw_text(
        g,
        if col1_w < 102.0 {
            if data.auto_boost_active { "Video · Boost" } else { "Video" }
        } else if data.auto_boost_active {
            "VIDEO · Auto-Boost"
        } else {
            "VIDEO · Toàn màn hình"
        },
        fonts.sub,
        pal.accent,
        RectF { X: col1_x, Y: y0 + 29.0, Width: col1_w, Height: 14.0 },
        false,
    );

    let mut div_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(pal.divider, &mut div_b);
    GdipFillRectangle(g, div_b as *mut GpBrush, col2_x - 4.0, y0 + 13.0, 1.0, 24.0);
    GdipFillRectangle(g, div_b as *mut GpBrush, col3_x - 4.0, y0 + 13.0, 1.0, 24.0);

    draw_text(
        g,
        &fmt_kwh_vi(data.today_kwh, false),
        fonts.num,
        if pal.light { 0xFF0284C7 } else { 0xFF38BDF8 },
        RectF { X: col2_x, Y: y0 + 11.0, Width: col2_w, Height: 18.0 },
        true,
    );
    draw_text(
        g,
        "Hôm nay",
        fonts.sub,
        pal.text_muted,
        RectF { X: col2_x, Y: y0 + 29.0, Width: col2_w, Height: 14.0 },
        true,
    );

    let green = if pal.light { 0xFF15803D } else { 0xFF30D158 };
    draw_text(
        g,
        &fmt_vnd_vi(data.today_vnd),
        fonts.num,
        green,
        RectF { X: col3_x, Y: y0 + 11.0, Width: col3_w, Height: 18.0 },
        true,
    );
    draw_text(
        g,
        "Tiền hôm nay",
        fonts.sub,
        pal.text_muted,
        RectF { X: col3_x, Y: y0 + 29.0, Width: col3_w, Height: 14.0 },
        true,
    );

    draw_micro_actions_vertical(g, st, y0 + 5.0, data.expanded, active_ui, pal.light, pal.text_sec);

    // Compact Row 2: Monthly total + Cinema app
    let y2 = y0 + 53.0;
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y2 - 4.0, w - 28.0, 1.0);
    draw_text(
        g,
        &format!("Tổng {}", data.cycle_label),
        fonts.row,
        pal.text_sec,
        RectF { X: 14.0, Y: y2 + 1.0, Width: (w - 196.0).max(80.0), Height: 16.0 },
        false,
    );
    let month_color: u32 = match data.budget_status.as_str() {
        "exceeded" => if pal.light { 0xFFDC2626 } else { 0xFFFF453A },
        "warning" => if pal.light { 0xFFC26B00 } else { 0xFFFF9F0A },
        _ => green,
    };
    draw_text(
        g,
        &format!("{} · {}", fmt_kwh_vi(data.month_kwh, false), fmt_vnd_vi(data.month_vnd)),
        fonts.row_bold,
        month_color,
        RectF { X: w - 186.0, Y: y2 + 1.0, Width: 172.0, Height: 16.0 },
        true,
    );

    let y3 = y0 + 78.0;
    let video_app = if !data.scene_app_name.is_empty() {
        data.scene_app_name.as_str()
    } else {
        "Video toàn màn hình"
    };
    draw_text(
        g,
        &format!("Đang xem · {}", video_app),
        fonts.sub,
        pal.text_muted,
        RectF { X: 14.0, Y: y3, Width: (w - 130.0).max(90.0), Height: 14.0 },
        false,
    );
    let right_hz = if data.refresh_hz >= 48 {
        format!("{} · {}Hz", data.power_plan_label, data.refresh_hz)
    } else {
        data.power_plan_label.clone()
    };
    draw_text(
        g,
        &right_hz,
        fonts.sub,
        pal.accent,
        RectF { X: w - 124.0, Y: y3, Width: 110.0, Height: 14.0 },
        true,
    );

    GdipDeleteBrush(div_b as *mut GpBrush);
}

unsafe fn render_expanded_drawer(
    g: *mut GpGraphics,
    w: f32,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    y_exp: f32,
) {
    let mut div_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(pal.divider, &mut div_b);
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y_exp - 4.0, w - 28.0, 1.0);

    let bar_x = 14.0f32;
    let bar_w = w - 28.0;
    let tot = data.wall_watts.max(1.0);
    let segs = [
        (data.cat_compute, 0xFF0A84FFu32, "CPU/GPU"),
        (data.cat_display, 0xFF38BDF8u32, "Màn hình"),
        (data.cat_peripheral, 0xFFFF9F0Au32, "Ngoại vi"),
        (data.cat_system, 0xFF8B5CF6u32, "PSU/Khác"),
    ];

    // Clipped rounded stacked bar
    let bar_path = create_rounded_rect_path(bar_x, y_exp + 2.0, bar_w, 6.0, 3.0);
    GdipSetClipPath(g, bar_path, CombineModeReplace);
    let mut cx = bar_x;
    for (sw, col, _) in segs {
        let frac = (sw / tot).clamp(0.0, 1.0) as f32;
        let seg_w = (bar_w * frac).max(2.0);
        let mut sb: *mut GpSolidFill = null_mut();
        GdipCreateSolidFill(col, &mut sb);
        GdipFillRectangle(g, sb as *mut GpBrush, cx, y_exp + 2.0, (seg_w - 1.5).max(1.0), 6.0);
        GdipDeleteBrush(sb as *mut GpBrush);
        cx += seg_w;
    }
    GdipResetClip(g);
    GdipDeletePath(bar_path);

    let col_w = bar_w / 4.0;
    for (i, (sw, col, lbl)) in segs.iter().enumerate() {
        let x0 = bar_x + (i as f32) * col_w;
        draw_text(
            g,
            lbl,
            fonts.tiny,
            *col,
            RectF { X: x0, Y: y_exp + 13.0, Width: col_w, Height: 14.0 },
            false,
        );
        draw_text(
            g,
            &format!("{:.0}W", sw),
            fonts.row_bold,
            pal.text_primary,
            RectF { X: x0, Y: y_exp + 27.0, Width: col_w, Height: 16.0 },
            false,
        );
    }

    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y_exp + 48.0, bar_w, 1.0);
    GdipDeleteBrush(div_b as *mut GpBrush);

    let top_lbl = if data.top_app_name.is_empty() {
        "Top app: —".to_string()
    } else {
        format!("Top app: {}", data.top_app_name)
    };
    draw_text(
        g,
        &top_lbl,
        fonts.tiny,
        pal.text_sec,
        RectF { X: 14.0, Y: y_exp + 53.0, Width: bar_w - 76.0, Height: 15.0 },
        false,
    );
    if data.top_app_watts > 0.05 {
        draw_text(
            g,
            &fmt_watts_vi(data.top_app_watts),
            fonts.row_bold,
            pal.text_primary,
            RectF { X: w - 86.0, Y: y_exp + 52.0, Width: 72.0, Height: 15.0 },
            true,
        );
    }

    let base_lbl = format!("Nếu không setup: {}", fmt_watts_vi(data.baseline_wall_watts));
    draw_text(
        g,
        &base_lbl,
        fonts.tiny,
        pal.text_muted,
        RectF { X: 14.0, Y: y_exp + 71.0, Width: (bar_w * 0.48).max(120.0), Height: 14.0 },
        false,
    );
    let green = if pal.light { 0xFF15803D } else { 0xFF30D158 };
    let sav_detail = format!(
        "Hôm nay -{} · Tháng -{}",
        fmt_kwh_vi(data.today_saved_kwh, true),
        fmt_vnd_vi(data.month_saved_vnd)
    );
    draw_text(
        g,
        &sav_detail,
        fonts.tiny,
        green,
        RectF { X: 14.0 + bar_w * 0.45, Y: y_exp + 71.0, Width: bar_w * 0.55, Height: 14.0 },
        true,
    );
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

    unsafe fn draw_mascot(&mut self, clock: &mascot::Clock, now: Instant) {
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts_mut(
            self.bits,
            self.width as usize * self.height as usize * 4,
        );
        self.sprite.draw(pixels, clock, now);
    }

    unsafe fn present(&self, hwnd: HWND, x: i32, y: i32, opacity: f32) {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (opacity.clamp(0.15, 1.0) * 255.0).round() as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            hwnd,
            HDC::default(),
            Some(&POINT { x, y }),
            Some(&SIZE { cx: self.width, cy: self.height }),
            self.dc,
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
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
            surface.present(hwnd, st.x, st.y, st.cur_opacity);
        }
    }
}

unsafe fn paint_hud(st: &mut HudWndState, data: &HudRenderData, now: Instant) {
    let banner_state = st.banner_metrics(now);
    let banner_h = banner_state
        .as_ref()
        .map(|(hf, _, _, _, _)| (BANNER_FULL_H_DIP * hf).max(0.0))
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
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
    GdipGraphicsClear(g, 0x00000000);
    GdipScaleWorldTransform(g, st.scale, st.scale, MatrixOrderPrepend);

    let is_light = data.light_theme;
    let active_ui = st.awake || st.dragging;
    let accent = st.cur_accent;
    let accent2 = st.cur_accent2;

    let pad = 3.5f32;
    let wf = w as f32;
    let hf = h as f32;
    let pw = wf - pad * 2.0;
    let ph = hf - pad * 2.0;

    // Soft layered outer shadow rings for depth
    fill_rounded_rect(g, pad - 1.5, pad + 0.5, pw + 3.0, ph + 2.5, 19.0, if is_light { 0x16000000 } else { 0x26000000 });
    fill_rounded_rect(g, pad - 0.5, pad + 0.5, pw + 1.0, ph + 1.0, 18.0, if is_light { 0x1C000000 } else { 0x36000000 });

    // Scene-tailored glass surface gradient
    let (bg_top, bg_bot) = match (data.scene, is_light) {
        (HudSceneKind::Game, false) => (0xF7181217, 0xF70B090E),
        (HudSceneKind::Game, true) => (0xF7FFFBF7, 0xF7F7EFE8),
        (HudSceneKind::Render, false) => (0xF7131424, 0xF70A0B14),
        (HudSceneKind::Render, true) => (0xF7FAF9FF, 0xF7EFEBF9),
        (HudSceneKind::Video, false) => (0xF60E151E, 0xF6080C12),
        (HudSceneKind::Video, true) => (0xF7F7FCFF, 0xF7EBF4FA),
        (HudSceneKind::Standard, false) => (0xF7141620, 0xF70C0D13),
        (HudSceneKind::Standard, true) => (0xF7FFFFFF, 0xF7F2F4FA),
    };

    let pill_path = create_rounded_rect_path(pad, pad, pw, ph, 17.5);
    fill_rounded_gradient_v(g, pad, pad, pw, ph, 17.5, bg_top, bg_bot);

    // Clip interior chrome, glows, banner, and body cleanly inside outer glass pill
    GdipSetClipPath(g, pill_path, CombineModeReplace);

    // Ambient top accent glow (stronger during Game/Render/Banner)
    let glow_alpha: u8 = if banner_state.is_some() {
        if is_light { 24 } else { 42 }
    } else if data.scene != HudSceneKind::Standard {
        if is_light { 18 } else { 32 }
    } else if is_light {
        10
    } else {
        18
    };
    let glow_rect = RectF { X: pad, Y: pad, Width: pw, Height: 42.0 };
    let mut gbr: *mut GpLineGradient = null_mut();
    GdipCreateLineBrushFromRect(
        &glow_rect,
        with_alpha(accent, glow_alpha),
        with_alpha(accent, 0),
        LinearGradientModeVertical,
        WrapModeTileFlipXY,
        &mut gbr,
    );
    GdipFillRectangle(g, gbr as *mut GpBrush, pad, pad, pw, 42.0);
    GdipDeleteBrush(gbr as *mut GpBrush);

    // Sleek top energy blade (signature mode indicator)
    let blade_w = if data.scene != HudSceneKind::Standard || banner_state.is_some() {
        (pw * 0.56).min(240.0)
    } else {
        (pw * 0.30).min(130.0)
    };
    let blade_alpha: u8 = if banner_state.is_some() || data.scene != HudSceneKind::Standard {
        220
    } else if active_ui {
        195
    } else {
        115
    };
    fill_rounded_gradient_h(
        g,
        pad + (pw - blade_w) * 0.5,
        pad + 0.5,
        blade_w,
        2.3,
        1.2,
        with_alpha(accent, blade_alpha),
        with_alpha(accent2, blade_alpha),
    );

    // Specular inner top glass rim highlight
    let mut spec_pen: *mut GpPen = null_mut();
    GdipCreatePen1(if is_light { 0xC0FFFFFF } else { 0x24FFFFFF }, 1.0, UnitPixel, &mut spec_pen);
    GdipDrawLine(g, spec_pen, pad + 18.0, pad + 1.0, pad + pw - 18.0, pad + 1.0);
    GdipDeletePen(spec_pen);

    let fonts = HudFonts::create();

    // Dynamic Island notification strip (animates height 0 -> 56 -> 0 at top of HUD)
    if let Some((_, content_alpha, rem, shimmer, ref banner)) = banner_state {
        if banner_h > 4.0 {
            draw_dynamic_island_banner(
                g,
                wf,
                pad,
                banner_h,
                content_alpha,
                rem,
                shimmer,
                banner,
                is_light,
                &fonts,
            );
            // Re-apply outer glass pill clip after inner banner clip reset
            GdipSetClipPath(g, pill_path, CombineModeReplace);
        }
    }

    let pal = Palette {
        light: is_light,
        text_primary: if is_light { 0xFF111114 } else { 0xFFF5F7FA },
        text_sec: if is_light { 0xFF565966 } else { 0xFFA1A6B5 },
        text_muted: if is_light { 0xFF6E7180 } else { 0xFF888D9C },
        divider: if is_light { 0x16000000 } else { 0x1AFFFFFF },
        tile_bg: if is_light { 0x0C000000 } else { 0x12FFFFFF },
        tile_border: if is_light { 0x16000000 } else { 0x1AFFFFFF },
        accent,
        accent2,
    };

    let y_body = pad + banner_h + scene_slide_y;
    match data.scene {
        HudSceneKind::Standard => render_standard_body(g, st, data, &pal, &fonts, y_body),
        HudSceneKind::Game => render_game_body(g, st, data, &pal, &fonts, y_body),
        HudSceneKind::Render => render_render_body(g, st, data, &pal, &fonts, y_body),
        HudSceneKind::Video => render_video_body(g, st, data, &pal, &fonts, y_body),
    }

    if data.expanded {
        let exp_offset = match data.scene {
            HudSceneKind::Standard => 112.0,
            HudSceneKind::Game => 142.0,
            HudSceneKind::Render => 144.0,
            HudSceneKind::Video => 108.0,
        };
        let y_exp = y_body + exp_offset;
        if y_exp + 20.0 < hf {
            render_expanded_drawer(g, wf, data, &pal, &fonts, y_exp);
            GdipSetClipPath(g, pill_path, CombineModeReplace);
        }
    }

    GdipResetClip(g);

    // Outer glass rim border (accent-tinted during active/Game/Render/Banner)
    let border_argb: u32 = if active_ui {
        with_alpha(accent, 195)
    } else if banner_state.is_some() {
        with_alpha(accent, 165)
    } else if data.scene != HudSceneKind::Standard {
        with_alpha(accent, if is_light { 115 } else { 130 })
    } else if is_light {
        0x2C111114
    } else {
        0x2CFFFFFF
    };
    stroke_rounded_rect(g, pad, pad, pw, ph, 17.5, border_argb, 1.15);
    GdipDeletePath(pill_path);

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
                    (412, 1.25, true, true),
                    (540, 1.0, true, false),
                ] {
                    let data = HudRenderData {
                        scene,
                        scene_app_name: app.into(),
                        mascot: HudMascot::for_scene(scene, mode, app),
                        mode_label: crate::automation::get_mode_meta(mode).name.to_string(),
                        mode_accent_argb: crate::hud::scene::mode_accent_argb(mode),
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
                        cpu_util_pct: 76.0,
                        gpu_watts: 98.0,
                        gpu_temp_c: 71.0,
                        gpu_util_pct: 84.0,
                        gpu_encode_pct: 54.0,
                        ram_used_gb: 14.5,
                        ram_total_gb: 32.0,
                        refresh_hz: 144,
                        auto_boost_active: scene != HudSceneKind::Standard,
                        ..Default::default()
                    };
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
                    let name = format!("{:?}-{width}.png", data.mascot).to_lowercase();
                    let file = std::fs::File::create(output.join(name)).unwrap();
                    let mut encoder = png::Encoder::new(file, surface.width as u32, surface.height as u32);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
                }
            }
            GdiplusShutdown(token);
        }
    }

    #[test]
    fn mascot_pauses_at_idle_and_animates_during_interaction_or_transitions() {
        let data = HudRenderData {
            visible: true,
            ..Default::default()
        };
        let shared = Arc::new(Mutex::new(data.clone()));
        let mut st = HudWndState::new(shared, Arc::new(|_| {}), &data, 1.0, 0, 0);
        st.client_animations = true;
        let now = Instant::now();

        // Settled idle HUD -> mascot rests at frame 0 (no idle timer)
        assert!(!st.mascot_should_animate(&data, now));

        // User wakes HUD (Alt+Click / interaction) -> animates
        st.awake = true;
        assert!(st.mascot_should_animate(&data, now));
        st.awake = false;

        // Dragging -> animates
        st.dragging = true;
        assert!(st.mascot_should_animate(&data, now));
        st.dragging = false;

        // Scene transition -> animates until transition finishes
        st.scene_transition_started = Some(now);
        assert!(st.mascot_should_animate(&data, now));
        st.scene_transition_started = None;

        // Reduced motion / animations disabled -> never animates
        st.client_animations = false;
        st.awake = true;
        assert!(!st.mascot_should_animate(&data, now));
    }
}
