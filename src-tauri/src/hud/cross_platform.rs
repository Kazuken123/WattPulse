//! Cross-platform floating HUD window for Linux & macOS backed by Tauri WebviewWindow (`hud.html`).

use std::sync::{Arc, Mutex};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder};

use super::{HudEvent, HudRenderData, HudSceneKind};

// The temporary banner shares the workload header's space in the WebView.
fn window_height(data: &HudRenderData) -> f64 {
    let base = if data.expanded { 244.0 } else { 124.0 };
    if data.scene != HudSceneKind::Standard || data.auto_boost_active {
        base + 52.0
    } else {
        base
    }
}

pub struct NativeHudHandle {
    app: Arc<Mutex<Option<AppHandle>>>,
    shared: Arc<Mutex<HudRenderData>>,
}

impl NativeHudHandle {
    pub fn spawn<F>(initial: HudRenderData, _on_event: F) -> Self
    where
        F: Fn(HudEvent) + Send + Sync + 'static,
    {
        Self {
            app: Arc::new(Mutex::new(None)),
            shared: Arc::new(Mutex::new(initial)),
        }
    }

    pub fn attach_app(&self, app: AppHandle) {
        if let Ok(mut g) = self.app.lock() {
            *g = Some(app.clone());
        }
        let data = self.shared.lock().map(|g| g.clone()).unwrap_or_default();
        self.apply_window_state(&app, &data);
    }

    pub fn update(&self, data: HudRenderData) {
        let prev = self.shared.lock().ok().map(|g| g.clone());
        if let Ok(mut g) = self.shared.lock() {
            *g = data.clone();
        }
        let should_sync = prev
            .map(|p| {
                p.visible != data.visible
                    || window_height(&p) != window_height(&data)
                    || p.width != data.width
                    || p.click_through != data.click_through
            })
            .unwrap_or(true);
        if should_sync {
            if let Some(app) = self.app.lock().ok().and_then(|g| g.clone()) {
                self.apply_window_state(&app, &data);
            }
        }
    }

    pub fn snap_top_right(&self) {
        if let Some(app) = self.app.lock().ok().and_then(|g| g.clone()) {
            if let Some(win) = app.get_webview_window("hud") {
                if let Ok(Some(mon)) = win.primary_monitor() {
                    let scale = mon.scale_factor().max(1.0);
                    let w = self.shared.lock().map(|g| g.width).unwrap_or(412) as f64;
                    let screen_w = mon.size().width as f64 / scale;
                    let x = (screen_w - w - 20.0).max(12.0);
                    let _ = win.set_position(LogicalPosition::new(x, 20.0));
                }
            }
        }
    }

    pub fn set_awake(&self, awake: bool) {
        if let Some(app) = self.app.lock().ok().and_then(|g| g.clone()) {
            if let Some(win) = app.get_webview_window("hud") {
                let click_through = self
                    .shared
                    .lock()
                    .map(|g| g.click_through)
                    .unwrap_or(true);
                let _ = win.set_ignore_cursor_events(click_through && !awake);
            }
        }
    }

    pub fn start_drag(&self) {
        if let Some(app) = self.app.lock().ok().and_then(|g| g.clone()) {
            if let Some(win) = app.get_webview_window("hud") {
                let _ = win.start_dragging();
            }
        }
    }

    pub fn finish_drag(&self) -> Option<(i32, i32)> {
        let app = self.app.lock().ok().and_then(|g| g.clone())?;
        let win = app.get_webview_window("hud")?;
        let pos = win.outer_position().ok()?;
        let scale = win.scale_factor().ok().unwrap_or(1.0).max(1.0);
        let x = (pos.x as f64 / scale).round() as i32;
        let y = (pos.y as f64 / scale).round() as i32;
        Some((x, y))
    }

    pub fn shutdown(&self) {
        if let Some(app) = self.app.lock().ok().and_then(|g| g.clone()) {
            if let Some(win) = app.get_webview_window("hud") {
                let _ = win.destroy();
            }
        }
    }

    fn apply_window_state(&self, app: &AppHandle, data: &HudRenderData) {
        let width = data.width.clamp(340, 540) as f64;
        let height = window_height(data);

        if !data.visible {
            if let Some(win) = app.get_webview_window("hud") {
                let _ = win.hide();
            }
            return;
        }

        if let Some(win) = app.get_webview_window("hud") {
            let _ = win.set_size(LogicalSize::new(width, height));
            let _ = win.set_ignore_cursor_events(data.click_through);
            let _ = win.show();
            return;
        }

        let mut builder = WebviewWindowBuilder::new(app, "hud", WebviewUrl::App("hud.html".into()))
            .title("WattPulse HUD")
            .inner_size(width, height)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .shadow(false)
            .visible(true);

        if let Some((x, y)) = data.saved_pos {
            builder = builder.position(x as f64, y as f64);
        }

        if let Ok(win) = builder.build() {
            let _ = win.set_ignore_cursor_events(data.click_through);
            if data.saved_pos.is_none() {
                if let Ok(Some(mon)) = win.primary_monitor() {
                    let scale = mon.scale_factor().max(1.0);
                    let screen_w = mon.size().width as f64 / scale;
                    let x = (screen_w - width - 20.0).max(12.0);
                    let _ = win.set_position(LogicalPosition::new(x, 20.0));
                }
            }
        }
    }
}
