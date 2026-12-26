//! Native Win32 + GDI+ Layered Floating HUD (`UpdateLayeredWindow`).
//! Runs on its own dedicated native Win32 thread with ZERO WebView2 / Chromium overhead!
//!
//! Preserves 100% of WattPulse HUD UX rules:
//! - Always-on-top (`HWND_TOPMOST`, `SWP_NOACTIVATE`) over fullscreen borderless games.
//! - Click-through by default (`WS_EX_TRANSPARENT`) so clicks pass cleanly to games behind it.
//! - Dimmed transparent when idle (`hudIdleOpacity`), NEVER brightens on hover!
//! - Holding `Alt` temporarily unlocks click-through so `Alt + Click #1` wakes the HUD, unlocks
//!   drag-and-drop AND scroll-wheel width resize (`340..540 px`, saved to SQLite).
//! - `Click #2` (while awake, without dragging) opens the React WebView2 Dashboard!
//! - Dragging saves exact `(x, y)` coordinates to SQLite across reboots.
//! - Global hotkey `Ctrl+Shift+W` toggles HUD visibility anytime.

use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use std::thread;

use super::{HudEvent, HudRenderData};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetDeviceCaps, ReleaseDC,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC, LOGPIXELSX,
};
use windows::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipClosePathFigure, GdipCreateFont, GdipCreateFontFamilyFromName,
    GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1, GdipCreateSolidFill, GdipCreateStringFormat,
    GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDeleteStringFormat, GdipDrawLine, GdipDrawPath, GdipDrawString,
    GdipFillEllipse, GdipFillPath, GdipFillPolygon, GdipFillRectangle, GdipGraphicsClear,
    GdipScaleWorldTransform, GdipSetSmoothingMode, GdipSetStringFormatAlign,
    GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput,
    FillModeAlternate, FontStyleBold, FontStyleRegular, GpBrush, GpFont, GpFontFamily, GpGraphics,
    GpPath, GpPen, GpSolidFill, GpStringFormat, MatrixOrderPrepend, PointF, RectF,
    SmoothingModeAntiAlias, StringAlignmentFar, StringAlignmentNear,
    TextRenderingHintAntiAliasGridFit, UnitPixel,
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
};

const WM_HUD_UPDATE: u32 = WM_APP + 10;
const WM_HUD_SNAP: u32 = WM_APP + 11;
const WM_HUD_WAKE: u32 = WM_APP + 12;
const WM_HUD_QUIT: u32 = WM_APP + 13;

const TIMER_ALT_POLL: usize = 1;
const TIMER_SLEEP: usize = 2;
const TIMER_TOPMOST: usize = 3;
const HOTKEY_TOGGLE_HUD: i32 = 0x5750; // "WP"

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
    h_dip: i32,
    scale: f32,
    expand_btn_rect: RECT, // logical DIPs
    open_btn_rect: RECT,
}

static HUD_STATE_PTR: Mutex<usize> = Mutex::new(0);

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

fn hud_height_dip(expanded: bool) -> i32 {
    if expanded { 210 } else { 120 }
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

fn run_hud_thread(
    shared: Arc<Mutex<HudRenderData>>,
    hwnd_out: Arc<Mutex<isize>>,
    on_event: Arc<dyn Fn(HudEvent) + Send + Sync>,
) {
    unsafe {
        // Initialize GDI+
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
        let h_dip = hud_height_dip(init.expanded);
        let w_px = (w_dip as f32 * scale).round() as i32;
        let h_px = (h_dip as f32 * scale).round() as i32;
        let (x, y) = init
            .saved_pos
            .map(|(dx, dy)| ((dx as f32 * scale).round() as i32, (dy as f32 * scale).round() as i32))
            .unwrap_or_else(|| default_top_right_px(w_px, scale));
        let (x, y) = clamp_pos_px(x, y, w_px, h_px);

        let state = Box::new(HudWndState {
            shared: shared.clone(),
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
            w_dip,
            h_dip,
            scale,
            expand_btn_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
            open_btn_rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        });
        let state_ptr = Box::into_raw(state);
        if let Ok(mut sp) = HUD_STATE_PTR.lock() {
            *sp = state_ptr as usize;
        }

        let ex_style = WS_EX_LAYERED
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE
            | if init.click_through { WS_EX_TRANSPARENT } else { windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0) };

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

        // Register global Ctrl+Shift+W hotkey
        let _ = RegisterHotKey(hwnd, HOTKEY_TOGGLE_HUD, MOD_CONTROL | MOD_SHIFT, b'W' as u32);
        // Poll Alt key every 60ms (zero CPU cost) & re-assert TOPMOST every 3s
        SetTimer(hwnd, TIMER_ALT_POLL, 60, None);
        SetTimer(hwnd, TIMER_TOPMOST, 3000, None);

        render_hud(hwnd, &mut *state_ptr);
        if init.visible {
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
            let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
            let new_w_dip = data.width.clamp(340, 540);
            let new_h_dip = hud_height_dip(data.expanded);
            if new_w_dip != st.w_dip || new_h_dip != st.h_dip {
                let old_w_px = (st.w_dip as f32 * st.scale).round() as i32;
                let new_w_px = (new_w_dip as f32 * st.scale).round() as i32;
                let new_h_px = (new_h_dip as f32 * st.scale).round() as i32;
                let right_edge = st.x + old_w_px;
                st.w_dip = new_w_dip;
                st.h_dip = new_h_dip;
                if data.saved_pos.is_none() {
                    let (dx, dy) = default_top_right_px(new_w_px, st.scale);
                    st.x = dx;
                    st.y = dy;
                } else {
                    let (cx, cy) = clamp_pos_px(right_edge - new_w_px, st.y, new_w_px, new_h_px);
                    st.x = cx;
                    st.y = cy;
                }
            }
            apply_click_through(hwnd, st, &data);
            if data.visible {
                render_hud(hwnd, st);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            } else {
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
            }
            LRESULT(0)
        }
        WM_HUD_QUIT => {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            LRESULT(0)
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
                _ => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let lx_px = (lparam.0 & 0xFFFF) as i16 as i32;
            let ly_px = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let lx = (lx_px as f32 / st.scale).round() as i32;
            let ly = (ly_px as f32 / st.scale).round() as i32;

            // Check expand chevron button hit
            if pt_in_rect(lx, ly, &st.expand_btn_rect) {
                let next_exp = st.shared.lock().map(|g| !g.expanded).unwrap_or(true);
                wake_hud(hwnd, st, 7000);
                (st.on_event)(HudEvent::ToggleExpanded(next_exp));
                return LRESULT(0);
            }
            // Check open dashboard micro button hit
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
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        nx,
                        ny,
                        w_px,
                        h_px,
                        SWP_NOACTIVATE,
                    );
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
                    // Click #1 (Alt+Click): ONLY wakes HUD & unlocks drag/scroll — never opens Dashboard!
                    wake_hud(hwnd, st, 6000);
                } else {
                    // Click #2 (while already awake, no drag): opens React Dashboard!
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
            // Never let accidental Alt+F4 or external WM_CLOSE kill the native HUD thread;
            // only explicit WM_HUD_QUIT (from Tray -> Quit) destroys the HUD.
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
// Crisp Anti-Aliased GDI+ Glass Pill Renderer -> UpdateLayeredWindow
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

unsafe fn create_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    let mut path: *mut GpPath = null_mut();
    GdipCreatePath(FillModeAlternate, &mut path);
    let d = r * 2.0;
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    path
}

unsafe fn draw_text(
    g: *mut GpGraphics,
    text: &str,
    font: *mut GpFont,
    argb: u32,
    rect: RectF,
    right_align: bool,
) {
    let mut brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(argb, &mut brush);
    let mut fmt: *mut GpStringFormat = null_mut();
    GdipCreateStringFormat(0, 0, &mut fmt);
    GdipSetStringFormatAlign(
        fmt,
        if right_align {
            StringAlignmentFar
        } else {
            StringAlignmentNear
        },
    );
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

unsafe fn render_hud(hwnd: HWND, st: &mut HudWndState) {
    let data = st.shared.lock().map(|g| g.clone()).unwrap_or_default();
    let w = st.w_dip;
    let h = st.h_dip;
    let w_px = (w as f32 * st.scale).round() as i32;
    let h_px = (h as f32 * st.scale).round() as i32;
    if w_px <= 0 || h_px <= 0 {
        return;
    }

    // Create 32-bit premultiplied ARGB DIB section at physical DPI resolution
    let hdc_mem = CreateCompatibleDC(HDC::default());
    let mut bi: BITMAPINFO = zeroed();
    bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w_px;
    bi.bmiHeader.biHeight = -h_px;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut std::ffi::c_void = null_mut();
    let Ok(hbmp): Result<HBITMAP, _> = CreateDIBSection(hdc_mem, &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(hdc_mem);
        return;
    };
    let old_obj = SelectObject(hdc_mem, hbmp);

    let mut g: *mut GpGraphics = null_mut();
    GdipCreateFromHDC(hdc_mem, &mut g);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
    GdipGraphicsClear(g, 0x00000000);
    // Scale vector canvas from logical DIPs to crisp physical pixels
    GdipScaleWorldTransform(g, st.scale, st.scale, MatrixOrderPrepend);

    let is_light = data.light_theme;
    let active_ui = st.awake || st.dragging;

    let bg_argb: u32 = if is_light { 0xF5F8F8FC } else { 0xF50E0F14 };
    let border_argb: u32 = if active_ui {
        0xAA0A84FF
    } else if is_light {
        0x2A111114
    } else {
        0x2AFFFFFF
    };
    let text_primary: u32 = if is_light { 0xFF111114 } else { 0xFFF5F5F7 };
    let text_sec: u32 = if is_light { 0xFF5C5C66 } else { 0xFF9A9AA6 };
    let text_muted: u32 = if is_light { 0xFF6E6E78 } else { 0xFF8E8E98 };
    let divider_argb: u32 = if is_light { 0x1A000000 } else { 0x1EFFFFFF };

    // Rounded glass pill background + hairline border
    let pad = 3.0f32;
    let pw = (w as f32) - pad * 2.0;
    let ph = (h as f32) - pad * 2.0;
    let pill = create_rounded_rect_path(pad, pad, pw, ph, 17.0);
    let mut bg_brush: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(bg_argb, &mut bg_brush);
    GdipFillPath(g, bg_brush as *mut GpBrush, pill);
    GdipDeleteBrush(bg_brush as *mut GpBrush);

    let mut border_pen: *mut GpPen = null_mut();
    GdipCreatePen1(border_argb, 1.2, UnitPixel, &mut border_pen);
    GdipDrawPath(g, border_pen, pill);
    GdipDeletePen(border_pen);
    GdipDeletePath(pill);

    // Fonts (Segoe UI + Consolas — crisp native Windows typography)
    let f_ui_w = to_wide("Segoe UI");
    let f_mono_w = to_wide("Consolas");
    let mut fam_ui: *mut GpFontFamily = null_mut();
    let mut fam_mono: *mut GpFontFamily = null_mut();
    GdipCreateFontFamilyFromName(PCWSTR(f_ui_w.as_ptr()), null_mut(), &mut fam_ui);
    GdipCreateFontFamilyFromName(PCWSTR(f_mono_w.as_ptr()), null_mut(), &mut fam_mono);

    let mut f_watts: *mut GpFont = null_mut();
    let mut f_num: *mut GpFont = null_mut();
    let mut f_sub: *mut GpFont = null_mut();
    let mut f_row: *mut GpFont = null_mut();
    let mut f_row_bold: *mut GpFont = null_mut();
    let mut f_tiny: *mut GpFont = null_mut();
    GdipCreateFont(fam_mono, 15.0, FontStyleBold.0, UnitPixel, &mut f_watts);
    GdipCreateFont(fam_mono, 13.5, FontStyleBold.0, UnitPixel, &mut f_num);
    GdipCreateFont(fam_ui, 10.0, FontStyleRegular.0, UnitPixel, &mut f_sub);
    GdipCreateFont(fam_ui, 11.2, FontStyleRegular.0, UnitPixel, &mut f_row);
    GdipCreateFont(fam_mono, 11.5, FontStyleBold.0, UnitPixel, &mut f_row_bold);
    GdipCreateFont(fam_ui, 10.2, FontStyleRegular.0, UnitPixel, &mut f_tiny);

    // --- ROW 1: Icon + Watts | Today kWh | Today VND | Micro buttons ---
    // Grip dots (2x3)
    let mut grip_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(if active_ui { 0xFF0A84FF } else { 0x48FFFFFF }, &mut grip_b);
    for r in 0..3 {
        for c in 0..2 {
            GdipFillEllipse(g, grip_b as *mut GpBrush, 13.0 + (c as f32) * 4.0, 17.0 + (r as f32) * 4.5, 2.2, 2.2);
        }
    }
    GdipDeleteBrush(grip_b as *mut GpBrush);

    // Blue lightning badge + crisp vector lightning bolt + live green dot
    let badge = create_rounded_rect_path(24.0, 13.0, 26.0, 26.0, 8.0);
    let mut bb: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(0x300A84FF, &mut bb);
    GdipFillPath(g, bb as *mut GpBrush, badge);
    GdipDeleteBrush(bb as *mut GpBrush);
    GdipDeletePath(badge);

    let bolt_pts = [
        PointF { X: 38.5, Y: 18.0 },
        PointF { X: 32.0, Y: 26.8 },
        PointF { X: 36.8, Y: 26.8 },
        PointF { X: 35.4, Y: 34.0 },
        PointF { X: 42.2, Y: 25.0 },
        PointF { X: 37.4, Y: 25.0 },
    ];
    let mut bolt_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(0xFF0A84FF, &mut bolt_b);
    GdipFillPolygon(g, bolt_b as *mut GpBrush, bolt_pts.as_ptr(), bolt_pts.len() as i32, FillModeAlternate);
    GdipDeleteBrush(bolt_b as *mut GpBrush);

    let mut dot_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(0xFF30D158, &mut dot_b);
    GdipFillEllipse(g, dot_b as *mut GpBrush, 45.0, 11.5, 6.5, 6.5);
    GdipDeleteBrush(dot_b as *mut GpBrush);

    let usable_right = (w as f32) - 34.0;
    let col1_x = 56.0f32;
    let col3_w = 104.0f32;
    let col2_w = 96.0f32;
    let col3_x = usable_right - col3_w;
    let col2_x = col3_x - col2_w - 8.0;

    // Live Watts
    draw_text(
        g,
        &fmt_watts_vi(data.wall_watts),
        f_watts,
        text_primary,
        RectF { X: col1_x, Y: 12.0, Width: 96.0, Height: 20.0 },
        false,
    );
    draw_text(
        g,
        "Công suất",
        f_sub,
        text_muted,
        RectF { X: col1_x, Y: 31.0, Width: 90.0, Height: 14.0 },
        false,
    );

    // Vertical hairline dividers
    let mut div_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(divider_argb, &mut div_b);
    GdipFillRectangle(g, div_b as *mut GpBrush, col2_x - 4.0, 15.0, 1.0, 24.0);
    GdipFillRectangle(g, div_b as *mut GpBrush, col3_x - 4.0, 15.0, 1.0, 24.0);

    // Today kWh
    draw_text(
        g,
        &fmt_kwh_vi(data.today_kwh, false),
        f_num,
        0xFF38BDF8,
        RectF { X: col2_x, Y: 13.0, Width: col2_w, Height: 18.0 },
        true,
    );
    draw_text(
        g,
        "Hôm nay",
        f_sub,
        text_muted,
        RectF { X: col2_x, Y: 31.0, Width: col2_w, Height: 14.0 },
        true,
    );

    // Today VND
    draw_text(
        g,
        &fmt_vnd_vi(data.today_vnd),
        f_num,
        0xFF30D158,
        RectF { X: col3_x, Y: 13.0, Width: col3_w, Height: 18.0 },
        true,
    );
    draw_text(
        g,
        "Tiền hôm nay",
        f_sub,
        text_muted,
        RectF { X: col3_x, Y: 31.0, Width: col3_w, Height: 14.0 },
        true,
    );

    // Micro action buttons on far right: Vector open arrow (top) & chevron (bottom)
    let btn_x = w - 26;
    st.open_btn_rect = RECT { left: btn_x - 2, top: 8, right: w - 6, bottom: 26 };
    st.expand_btn_rect = RECT { left: btn_x - 2, top: 27, right: w - 6, bottom: 46 };
    let mut icon_pen: *mut GpPen = null_mut();
    GdipCreatePen1(text_sec, 1.5, UnitPixel, &mut icon_pen);
    let bx = (btn_x as f32) + 4.0;
    // Diagonal open arrow
    GdipDrawLine(g, icon_pen, bx, 21.0, bx + 7.5, 13.5);
    GdipDrawLine(g, icon_pen, bx + 3.0, 13.5, bx + 7.5, 13.5);
    GdipDrawLine(g, icon_pen, bx + 7.5, 13.5, bx + 7.5, 18.0);
    // Expand / Collapse chevron
    if data.expanded {
        GdipDrawLine(g, icon_pen, bx, 38.0, bx + 4.0, 34.0);
        GdipDrawLine(g, icon_pen, bx + 4.0, 34.0, bx + 8.0, 38.0);
    } else {
        GdipDrawLine(g, icon_pen, bx, 34.0, bx + 4.0, 38.0);
        GdipDrawLine(g, icon_pen, bx + 4.0, 38.0, bx + 8.0, 34.0);
    }
    GdipDeletePen(icon_pen);

    // --- ROW 2: Monthly Total + Mode Dot ---
    let y_row2 = 54.0f32;
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y_row2 - 4.0, (w as f32) - 28.0, 1.0);
    let mut mode_b: *mut GpSolidFill = null_mut();
    GdipCreateSolidFill(data.mode_accent_argb, &mut mode_b);
    GdipFillEllipse(g, mode_b as *mut GpBrush, 15.0, y_row2 + 5.0, 6.0, 6.0);
    GdipDeleteBrush(mode_b as *mut GpBrush);

    draw_text(
        g,
        &format!("Tổng {}", data.cycle_label),
        f_row,
        text_sec,
        RectF { X: 26.0, Y: y_row2, Width: (w as f32) - 185.0, Height: 17.0 },
        false,
    );

    let month_color: u32 = match data.budget_status.as_str() {
        "exceeded" => 0xFFFF453A,
        "warning" => 0xFFFF9F0A,
        _ => 0xFF30D158,
    };
    let month_right_str = format!("{} · {}", fmt_kwh_vi(data.month_kwh, false), fmt_vnd_vi(data.month_vnd));
    draw_text(
        g,
        &month_right_str,
        f_row_bold,
        month_color,
        RectF { X: (w as f32) - 195.0, Y: y_row2, Width: 180.0, Height: 17.0 },
        true,
    );

    // --- ROW 3: Counterfactual Savings Strip ---
    let y_row3 = 82.0f32;
    GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y_row3 - 4.0, (w as f32) - 28.0, 1.0);

    let sav_left = if data.saved_watts_now >= 0.5 {
        format!("● Tiết kiệm  -{:.0}W", data.saved_watts_now)
    } else {
        "● Tiết kiệm  Tự do".to_string()
    };
    draw_text(
        g,
        &sav_left,
        f_row,
        if data.saved_watts_now >= 0.5 { 0xFF30D158 } else { text_muted },
        RectF { X: 14.0, Y: y_row3, Width: 165.0, Height: 17.0 },
        false,
    );

    let use_month_sav = data.month_saved_kwh > data.today_saved_kwh + 0.005;
    let disp_sav_kwh = if use_month_sav { data.month_saved_kwh } else { data.today_saved_kwh };
    let disp_sav_vnd = if use_month_sav { data.month_saved_vnd } else { data.today_saved_vnd };
    let sav_right = format!("{} · {}", fmt_kwh_vi(disp_sav_kwh, true), fmt_vnd_vi(disp_sav_vnd));
    draw_text(
        g,
        &sav_right,
        f_row_bold,
        0xFF30D158,
        RectF { X: (w as f32) - 195.0, Y: y_row3, Width: 180.0, Height: 17.0 },
        true,
    );

    // --- EXPANDED TELEMETRY PANEL ---
    if data.expanded {
        let y_exp = 112.0f32;
        GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y_exp - 4.0, (w as f32) - 28.0, 1.0);

        let bar_x = 14.0f32;
        let bar_w = (w as f32) - 28.0;
        let tot = data.wall_watts.max(1.0);
        let segs = [
            (data.cat_compute, 0xFF0A84FFu32, "CPU/GPU"),
            (data.cat_display, 0xFF38BDF8u32, "Màn hình"),
            (data.cat_peripheral, 0xFFFF9F0Au32, "Ngoại vi"),
            (data.cat_system, 0xFF7B79FFu32, "PSU/Khác"),
        ];

        let mut cx = bar_x;
        for (sw, col, _) in segs {
            let frac = (sw / tot).clamp(0.0, 1.0) as f32;
            let seg_w = (bar_w * frac).max(2.0);
            let mut sb: *mut GpSolidFill = null_mut();
            GdipCreateSolidFill(col, &mut sb);
            GdipFillRectangle(g, sb as *mut GpBrush, cx, y_exp + 2.0, seg_w - 1.5, 5.5);
            GdipDeleteBrush(sb as *mut GpBrush);
            cx += seg_w;
        }

        let col_w = bar_w / 4.0;
        for (i, (sw, col, lbl)) in segs.iter().enumerate() {
            let x0 = bar_x + (i as f32) * col_w;
            draw_text(
                g,
                lbl,
                f_tiny,
                *col,
                RectF { X: x0, Y: y_exp + 12.0, Width: col_w, Height: 14.0 },
                false,
            );
            draw_text(
                g,
                &format!("{:.0}W", sw),
                f_row_bold,
                text_primary,
                RectF { X: x0, Y: y_exp + 26.0, Width: col_w, Height: 16.0 },
                false,
            );
        }

        GdipFillRectangle(g, div_b as *mut GpBrush, 14.0, y_exp + 48.0, bar_w, 1.0);
        let top_lbl = if data.top_app_name.is_empty() {
            "Top app: —".to_string()
        } else {
            format!("Top app: {}", data.top_app_name)
        };
        draw_text(
            g,
            &top_lbl,
            f_tiny,
            text_sec,
            RectF { X: 14.0, Y: y_exp + 53.0, Width: bar_w - 75.0, Height: 15.0 },
            false,
        );
        if data.top_app_watts > 0.05 {
            draw_text(
                g,
                &fmt_watts_vi(data.top_app_watts),
                f_row_bold,
                text_primary,
                RectF { X: (w as f32) - 85.0, Y: y_exp + 52.0, Width: 70.0, Height: 15.0 },
                true,
            );
        }

        let base_lbl = format!("Nếu không setup: {}", fmt_watts_vi(data.baseline_wall_watts));
        draw_text(
            g,
            &base_lbl,
            f_tiny,
            text_muted,
            RectF { X: 14.0, Y: y_exp + 71.0, Width: 175.0, Height: 14.0 },
            false,
        );
        let sav_detail = format!(
            "Hôm nay -{} · Tháng -{}",
            fmt_kwh_vi(data.today_saved_kwh, true),
            fmt_vnd_vi(data.month_saved_vnd)
        );
        draw_text(
            g,
            &sav_detail,
            f_tiny,
            0xFF30D158,
            RectF { X: 185.0, Y: y_exp + 71.0, Width: (w as f32) - 200.0, Height: 14.0 },
            true,
        );
    }

    // Cleanup GDI+ resources
    GdipDeleteBrush(div_b as *mut GpBrush);
    GdipDeleteFont(f_watts);
    GdipDeleteFont(f_num);
    GdipDeleteFont(f_sub);
    GdipDeleteFont(f_row);
    GdipDeleteFont(f_row_bold);
    GdipDeleteFont(f_tiny);
    GdipDeleteFontFamily(fam_ui);
    GdipDeleteFontFamily(fam_mono);
    GdipDeleteGraphics(g);

    // Apply per-pixel + master alpha transparency via UpdateLayeredWindow!
    let opacity = if active_ui {
        data.active_opacity.clamp(0.75, 1.0)
    } else {
        data.idle_opacity.clamp(0.15, 0.75)
    };
    let master_alpha = (opacity * 255.0).round() as u8;

    let pt_dst = POINT { x: st.x, y: st.y };
    let sz = SIZE { cx: w_px, cy: h_px };
    let pt_src = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: master_alpha,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let _ = UpdateLayeredWindow(
        hwnd,
        HDC::default(),
        Some(&pt_dst),
        Some(&sz),
        hdc_mem,
        Some(&pt_src),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );

    SelectObject(hdc_mem, old_obj);
    let _ = DeleteObject(hbmp);
    let _ = DeleteDC(hdc_mem);
}
