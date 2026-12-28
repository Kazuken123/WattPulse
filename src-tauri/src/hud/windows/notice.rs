//! WattPulse-only reminders. The HUD thread owns the HWND and all GDI objects.
//! Producers only replace queue entries and post a wakeup. No idle window or timer.
//! The sign has HUD-level always-on-top priority so it appears over desktop,
//! Focus Assist, and fullscreen apps without stealing focus. Active alerts and
//! keyboard actions live in the dashboard. Screen readers and high contrast use
//! Windows notifications. Power countdowns always bypass this queue.
use super::*;
use crate::automation::{get_mode_meta, send_windows_native_toast};
use crate::types::ActiveAlertItem;
use std::collections::VecDeque;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GWL_STYLE, MA_NOACTIVATE,
    SPI_GETHIGHCONTRAST, SPI_GETMESSAGEDURATION, SPI_GETSCREENREADER, SWP_SHOWWINDOW,
    WM_CANCELMODE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_MOUSEACTIVATE, WM_RBUTTONUP, WS_MAXIMIZE,
    WS_THICKFRAME,
};

mod art;
mod sfx;
#[cfg(test)]
mod tests;
use art::{Pose, HEIGHT, WIDTH};

const WAKE: u32 = WM_APP + 15;
const RECHECK: u32 = WM_APP + 16;
const CLOSE: u32 = WM_APP + 17;
const CANCEL: u32 = WM_APP + 18;
const LEAVE: u32 = 0x02A3; // WM_MOUSELEAVE
const TIMER: usize = 1;
const CLASS: PCWSTR = w!("WattPulseMascotSign");
const LIMIT: usize = 5;

struct Notice {
    alert: ActiveAlertItem,
    mode: String,
    created: Instant,
}

impl Notice {
    fn critical(&self) -> bool {
        self.alert.severity == "critical"
    }

    fn fallback(&self) {
        #[cfg(test)]
        if tests::intercept_fallback(&self.alert) {
            return;
        }
        send_windows_native_toast(
            &self.alert.title,
            &self.alert.body,
            Some(&self.alert.id),
            self.alert.reminder_interval_min,
            get_mode_meta(&self.mode).name,
        );
    }
}

#[derive(Default)]
struct Queue {
    hud: isize,
    paused: bool,
    visible: Option<String>,
    last_fallback: Option<Instant>,
    items: VecDeque<Arc<Notice>>,
}

impl Queue {
    fn wake(&self) -> bool {
        self.hud != 0
            && unsafe { PostMessageW(HWND(self.hud as *mut _), WAKE, WPARAM(0), LPARAM(0)).is_ok() }
    }

    fn reserve_fallback(&mut self, item: &Notice) -> bool {
        if !item.critical()
            && self
                .last_fallback
                .is_some_and(|last| last.elapsed() < Duration::from_secs(6))
        {
            return false;
        }
        self.last_fallback = Some(Instant::now());
        true
    }

    fn enqueue(&mut self, item: Arc<Notice>) {
        // First item includes the visible card. Repeated taps don't restart its clock.
        if let Some(index) = self.items.iter().position(|n| n.alert.id == item.alert.id) {
            if self.visible.as_ref() == Some(&item.alert.id)
                && self.items[index].critical() == item.critical()
            {
                return;
            }
            self.items.remove(index);
        }
        // One visible and at most one pending app mitigation per burst.
        if item.alert.id.starts_with("vampire:") {
            if let Some(slot) = self
                .items
                .iter_mut()
                .skip(1)
                .find(|n| n.alert.id.starts_with("vampire:"))
            {
                *slot = item;
                return;
            }
        }
        if item.critical() {
            let index = self.items.iter().take_while(|n| n.critical()).count();
            self.items.insert(index, item);
        } else {
            self.items.push_back(item);
        }
        self.items.truncate(LIMIT);
    }
}

#[derive(Clone, Default)]
pub struct Notifications(Arc<Mutex<Queue>>);

impl Notifications {
    pub fn send(&self, alert: &ActiveAlertItem, mode: &str) {
        let item = Arc::new(Notice {
            alert: alert.clone(),
            mode: mode.into(),
            created: Instant::now(),
        });
        if let Ok(mut q) = self.0.lock() {
            // A second concurrent critical reminder cannot wait behind hover.
            let urgent_busy = item.critical()
                && q.items
                    .front()
                    .is_some_and(|n| n.critical() && n.alert.id != alert.id);
            if q.paused || (!urgent_busy && q.wake()) {
                q.enqueue(item);
                return;
            }
            if !q.reserve_fallback(&item) {
                return;
            }
        }
        item.fallback();
    }

    pub fn withdraw(&self, id: &str) {
        if let Ok(mut q) = self.0.lock() {
            q.items.retain(|n| n.alert.id != id);
            q.wake();
        }
    }

    pub fn sync(&self, enabled: bool, power_warning: bool) {
        if let Ok(mut q) = self.0.lock() {
            let before = q.items.len();
            if !enabled {
                q.items.retain(|n| n.alert.id == "test-alert");
            }
            if q.paused != power_warning || before != q.items.len() {
                q.paused = power_warning;
                if power_warning {
                    q.visible = None;
                }
                q.wake();
            }
        }
    }

    fn current(&self) -> Option<Arc<Notice>> {
        let mut q = self.0.lock().ok()?;
        q.items
            .retain(|n| n.critical() || n.created.elapsed() < Duration::from_secs(300));
        if q.paused {
            None
        } else {
            q.items.front().cloned()
        }
    }

    fn finish(&self, shown: &Arc<Notice>) {
        if let Ok(mut q) = self.0.lock() {
            q.items.retain(|item| !Arc::ptr_eq(item, shown));
            q.visible = None;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Placement {
    x: i32,
    y: i32,
    scale: f32,
}

impl Placement {
    fn new(work: RECT, scale: f32) -> Option<Self> {
        let width = (WIDTH * scale).ceil() as i32;
        let height = (HEIGHT * scale).ceil() as i32;
        let x = work.right - width;
        let y = work.bottom - height;
        (x >= work.left && y >= work.top).then_some(Self { x, y, scale })
    }
}

fn fullscreen(r: RECT, screen: RECT, style: u32) -> bool {
    // With an auto-hidden taskbar a maximized, resizable desktop window can
    // exactly cover rcMonitor too. Keep borderless players and games excluded.
    let zoomed_window = WS_MAXIMIZE.0 | WS_THICKFRAME.0;
    style & zoomed_window != zoomed_window
        && r.left <= screen.left
        && r.top <= screen.top
        && r.right >= screen.right
        && r.bottom >= screen.bottom
}

fn notice_rect(work: RECT, monitor: RECT, fg_fullscreen: bool) -> RECT {
    if fg_fullscreen {
        monitor
    } else {
        work
    }
}

unsafe fn system_parameter<T>(
    action: windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_ACTION,
    size: u32,
    value: &mut T,
) -> bool {
    SystemParametersInfoW(
        action,
        size,
        Some((value as *mut T).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    )
    .is_ok()
}

// Screen readers and High Contrast route to accessible native notifications.
// Otherwise the mascot sign always renders with HUD-level always-on-top priority
// (never suppressed by Focus Assist, Quiet Hours, or fullscreen windows).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Blocked {
    #[cfg_attr(not(test), allow(dead_code))]
    Quiet,
    Native,
}

unsafe fn placement() -> Result<Placement, Blocked> {
    let mut reader = BOOL(0);
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    if (system_parameter(SPI_GETSCREENREADER, 0, &mut reader) && reader.as_bool())
        || (system_parameter(SPI_GETHIGHCONTRAST, contrast.cbSize, &mut contrast)
            && contrast.dwFlags.contains(HCF_HIGHCONTRASTON))
    {
        return Err(Blocked::Native);
    }
    let fg = GetForegroundWindow();
    let desktop = fg.is_invalid() || fg == GetShellWindow() || fg == GetDesktopWindow();
    let monitor = if desktop {
        let mut point = POINT::default();
        GetCursorPos(&mut point).map_err(|_| Blocked::Native)?;
        MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
    } else {
        MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(monitor, &mut info).as_bool() {
        return Err(Blocked::Native);
    }
    let fg_fullscreen = if !desktop {
        let mut bounds = RECT::default();
        GetWindowRect(fg, &mut bounds).is_ok()
            && fullscreen(bounds, info.rcMonitor, GetWindowLongW(fg, GWL_STYLE) as u32)
    } else {
        false
    };
    let (mut x, mut y) = (96, 96);
    if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() || x == 0 {
        x = 96;
    }
    let scale = x as f32 / 96.0;
    let primary_rect = notice_rect(info.rcWork, info.rcMonitor, fg_fullscreen);
    Placement::new(primary_rect, scale)
        .or_else(|| Placement::new(info.rcMonitor, scale))
        .ok_or(Blocked::Native)
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let signal = match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => RECHECK,
        WM_CLOSE => CLOSE,
        WM_CANCELMODE => CANCEL,
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    };
    let _ = PostMessageW(hwnd, signal, WPARAM(0), LPARAM(0));
    LRESULT(0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Close,
    Open,
    Dismiss,
}

struct Sign {
    hwnd: HWND,
    item: Arc<Notice>,
    place: Placement,
    surface: Surface,
    light: bool,
    animated: bool,
    started: Instant,
    exit_ms: u64,
    hover: Option<Action>,
    pressed: Option<Action>,
    paused_at: Option<u64>,
    drawn_ms: u64,
    last_topmost_ms: u64,
    sfx: sfx::CueTracker,
}

impl Drop for Sign {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Sign {
    unsafe fn show(item: Arc<Notice>, light: bool, place: Placement, elapsed: u64) -> Option<Self> {
        let surface = Surface::new(
            (WIDTH * place.scale).ceil() as i32,
            (HEIGHT * place.scale).ceil() as i32,
        )?;
        let instance: HINSTANCE = GetModuleHandleW(PCWSTR::null()).ok()?.into();
        let name = to_wide(&format!(
            "WattPulse · {} · {}",
            item.alert.title, item.alert.body
        ));
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            PCWSTR(name.as_ptr()),
            WS_POPUP,
            place.x,
            place.y,
            surface.width,
            surface.height,
            HWND::default(),
            None,
            instance,
            None,
        )
        .ok()?;
        let mut seconds = 0u32;
        system_parameter(SPI_GETMESSAGEDURATION, 0, &mut seconds);
        let animated = client_animations_enabled();
        let exit_ms = seconds.max(6) as u64 * 1000
            + if animated && !item.critical() {
                art::ENTER
            } else {
                0
            };
        let critical = item.critical();
        let mut sign = Self {
            hwnd,
            item,
            place,
            surface,
            light,
            animated,
            started: Instant::now() - Duration::from_millis(elapsed.min(exit_ms - 1)),
            exit_ms,
            pressed: None,
            hover: None,
            paused_at: None,
            drawn_ms: 0,
            last_topmost_ms: 0,
            sfx: sfx::CueTracker::new(elapsed, exit_ms, animated, critical),
        };
        sign.paint().ok()?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        Some(sign)
    }

    unsafe fn ensure_topmost(&self) {
        let _ = SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }

    fn elapsed(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    // Pause on the exact displayed pose so a button cannot move under a pointer.
    unsafe fn paint(&mut self) -> Result<bool, ()> {
        let _ = KillTimer(self.hwnd, TIMER);
        let now = self.paused_at.unwrap_or_else(|| self.elapsed());
        let Some(pose) = Pose::at(now, self.exit_ms, self.animated, self.item.critical()) else {
            if let Some(cue) = self.sfx.trigger_retract() {
                sfx::play(cue);
            }
            return Ok(false);
        };
        let transparent = !pose.ready;
        let mut flags = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
        if (flags & WS_EX_TRANSPARENT.0 != 0) != transparent {
            flags ^= WS_EX_TRANSPARENT.0;
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, flags as i32);
        }
        if !art::paint(
            &self.surface,
            self.place.scale,
            &self.item,
            self.light,
            self.hover,
            pose,
        ) || !self
            .surface
            .present(self.hwnd, self.place.x, self.place.y, pose.alpha, None)
        {
            return Err(());
        }
        if now == 0 || now.saturating_sub(self.last_topmost_ms) >= 500 {
            self.ensure_topmost();
            self.last_topmost_ms = now;
        }
        if let Some(cue) = self.sfx.update(now) {
            sfx::play(cue);
        }
        #[cfg(test)]
        tests::record_frame(self, now, pose.alpha);
        self.drawn_ms = now;
        let deadline = if self.paused_at.is_some() {
            self.exit_ms + 15_000
        } else {
            pose.next_ms
        };
        let delay = deadline
            .saturating_sub(self.elapsed())
            .clamp(1, u32::MAX as u64) as u32;
        (SetTimer(self.hwnd, TIMER, delay, None) != 0)
            .then_some(true)
            .ok_or(())
    }

    unsafe fn set_hover(&mut self, hit: Option<Action>) -> Result<(), ()> {
        self.hover = hit;
        self.paint().map(|_| ())
    }

    unsafe fn interact(&mut self, msg: &MSG) -> Result<Option<Action>, ()> {
        let pos = msg.lParam.0;
        let x = (pos as i16) as f32 / self.place.scale;
        let y = ((pos >> 16) as i16) as f32 / self.place.scale;
        let hit = Pose::at(
            self.drawn_ms,
            self.exit_ms,
            self.animated,
            self.item.critical(),
        )
        .and_then(|p| p.hit(x, y));
        match msg.message {
            WM_TIMER => {
                if self.paused_at.is_some() && self.elapsed() >= self.exit_ms + 15_000 {
                    return Ok(Some(Action::Close));
                }
                if !self.paint()? {
                    return Ok(Some(Action::Close));
                }
            }
            CLOSE | WM_RBUTTONUP => return Ok(Some(Action::Close)),
            WM_LBUTTONDOWN => self.pressed = hit,
            WM_LBUTTONUP => {
                if self.pressed.take() == hit {
                    return Ok(hit);
                }
            }
            WM_MOUSEMOVE => {
                let entered = self.paused_at.is_none();
                if entered {
                    if !Pose::at(
                        self.drawn_ms,
                        self.exit_ms,
                        self.animated,
                        self.item.critical(),
                    )
                    .is_some_and(|p| p.ready)
                    {
                        return Ok(None);
                    }
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        ..Default::default()
                    };
                    if TrackMouseEvent(&mut track).is_ok() {
                        self.paused_at = Some(self.drawn_ms);
                    }
                }
                if hit.is_some() {
                    if let Ok(hand) = LoadCursorW(HINSTANCE::default(), IDC_HAND) {
                        SetCursor(hand);
                    }
                }
                if self.hover != hit || entered {
                    self.set_hover(hit)?;
                }
            }
            LEAVE | CANCEL => {
                self.pressed = None;
                let Some(ms) = self.paused_at.take() else {
                    return Ok(None);
                };
                self.started = Instant::now() - Duration::from_millis(ms);
                self.exit_ms = self.exit_ms.max(self.elapsed() + 1500);
                self.sfx.set_exit_ms(self.exit_ms);
                self.set_hover(None)?;
            }
            _ => {}
        }
        Ok(None)
    }
}

pub(super) struct Presenter {
    notices: Notifications,
    sign: Option<Sign>,
    // Prevent a failed frame from replaying the climb on each telemetry tick.
    failed: Option<Arc<Notice>>,
}

impl Presenter {
    pub(super) unsafe fn new(hud: HWND, notices: Notifications) -> Self {
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into(),
            hCursor: LoadCursorW(HINSTANCE::default(), IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        });
        if let Ok(mut q) = notices.0.lock() {
            q.hud = hud.0 as isize;
        }
        Self {
            notices,
            sign: None,
            failed: None,
        }
    }

    unsafe fn advance(&mut self, shared: &Mutex<HudRenderData>) {
        let Some(item) = self.notices.current() else {
            self.sign = None;
            self.failed = None;
            return;
        };
        let target = if self
            .failed
            .as_ref()
            .is_some_and(|old| Arc::ptr_eq(old, &item))
        {
            Err(Blocked::Native)
        } else {
            self.failed = None;
            placement()
        };
        self.present(item, target, shared);
    }

    unsafe fn present(
        &mut self,
        item: Arc<Notice>,
        target: Result<Placement, Blocked>,
        shared: &Mutex<HudRenderData>,
    ) {
        let light = shared.lock().is_ok_and(|data| data.light_theme);
        if let Some(sign) = &self.sign {
            if Arc::ptr_eq(&item, &sign.item)
                && target == Ok(sign.place)
                && sign.light == light
                && sign.animated == client_animations_enabled()
            {
                // Maintain HUD-level topmost Z-order on every telemetry tick.
                sign.ensure_topmost();
                return;
            }
        }
        let old = self.sign.take();
        let elapsed = old
            .as_ref()
            .filter(|s| Arc::ptr_eq(&s.item, &item))
            .map_or(0, |s| s.drawn_ms);
        drop(old);
        if let Ok(mut q) = self.notices.0.lock() {
            q.visible = None;
        }
        match target {
            // Suppression isn't a rendering failure. Keep the coalesced front
            // in memory until a later telemetry update, even if it was visible.
            Err(Blocked::Quiet) if !item.critical() => return,
            Ok(place) => {
                if let Some(sign) = Sign::show(item.clone(), light, place, elapsed) {
                    if let Ok(mut q) = self.notices.0.lock() {
                        q.visible = Some(item.alert.id.clone());
                    }
                    self.sign = Some(sign);
                    return;
                }
                self.failed = Some(item.clone());
            }
            _ => {}
        }
        // Critical notices always reach the native surface. Space out other
        // fallbacks rather than launching a PowerShell process per queued item.
        if self
            .notices
            .0
            .lock()
            .is_ok_and(|mut q| q.reserve_fallback(&item))
        {
            self.notices.finish(&item);
            self.failed = None;
            item.fallback();
        }
    }

    pub(super) unsafe fn handle(
        &mut self,
        msg: &MSG,
        shared: &Mutex<HudRenderData>,
        emit: &dyn Fn(HudEvent),
    ) -> bool {
        // The HUD already wakes for telemetry when hidden. No polling timer.
        if msg.message == WAKE || msg.message == WM_HUD_UPDATE {
            self.advance(shared);
            return msg.message == WAKE;
        }
        let Some(sign) = &mut self.sign else {
            return false;
        };
        if msg.hwnd != sign.hwnd {
            return false;
        }
        if msg.message == RECHECK {
            self.advance(shared);
            return true;
        }
        match sign.interact(msg) {
            Ok(None) => return false,
            Err(()) => {
                let item = sign.item.clone();
                self.failed = Some(item.clone());
                self.present(item, Err(Blocked::Native), shared);
            }
            Ok(Some(action)) => {
                let mut sign = self.sign.take().unwrap();
                if let Some(cue) = sign.sfx.trigger_retract() {
                    sfx::play(cue);
                }
                self.notices.finish(&sign.item);
                let id = sign.item.alert.id.clone();
                drop(sign);
                match action {
                    Action::Open => emit(HudEvent::OpenDashboard),
                    Action::Dismiss => emit(HudEvent::DismissAlert(id)),
                    Action::Close => {}
                }
                self.advance(shared);
            }
        }
        true
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        if let Ok(mut q) = self.notices.0.lock() {
            q.hud = 0;
            q.items.clear();
        }
    }
}
