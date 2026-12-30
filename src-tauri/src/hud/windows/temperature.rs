//! Game only. Draw into the existing full telemetry surface, never the sprite timer.
use super::*;
use crate::thermal_history::{bounds, project, MAX_GAP_MS};
use crate::types::{ThermalHistory, ThermalSample};
use windows::Win32::Graphics::GdiPlus::{
    DashStyleDash, GdipCreatePen1, GdipDeletePen, GdipDrawLines, GdipSetPenDashStyle,
    SmoothingModeAntiAlias,
};

// Same GPU-first order as the workload tiles. CPU is solid, GPU dashed.
pub(super) fn colors(light: bool) -> [u32; 2] {
    if light { [0xFFB45309, 0xFF1558B5] } else { [0xFFFFBD70, 0xFF83B7FF] }
}

fn segments(
    history: &ThermalHistory,
    plot: RectF,
    limits: (f64, f64),
    value: fn(&ThermalSample) -> Option<f64>,
    mut draw: impl FnMut(&[PointF], bool),
) {
    let Some(last) = history.samples.back() else { return };
    let mut points = Vec::with_capacity(history.samples.len());
    let mut previous = None;
    for sample in &history.samples {
        let reading = value(sample);
        if reading.is_none() || previous.is_some_and(|ts| sample.ts - ts > MAX_GAP_MS) {
            if !points.is_empty() {
                draw(&points, false);
                points.clear();
            }
        }
        if let Some(c) = reading {
            let (x, y) = project(last.ts - sample.ts, c, limits);
            points.push(PointF {
                X: (plot.X as f64 + plot.Width as f64 * x) as f32,
                Y: (plot.Y as f64 + plot.Height as f64 * y) as f32,
            });
        }
        previous = Some(sample.ts);
    }
    if !points.is_empty() {
        draw(&points, true);
    }
}

pub(super) unsafe fn draw(
    g: *mut GpGraphics,
    data: &HudRenderData,
    pal: &Palette,
    fonts: &HudFonts,
    w: f32,
    y: f32,
) {
    let history = &data.thermal_history;
    let plot = rect(67.0, y + 3.0, w - 119.0, 31.0);
    let [gpu, cpu] = colors(pal.light);
    fill_rects(g, &[
        rect(15.0, y + 9.0, 5.0, 2.0),
        rect(22.0, y + 9.0, 5.0, 2.0),
    ], gpu);
    fill_rects(g, &[rect(15.0, y + 26.0, 12.0, 2.0)], cpu);
    draw_text(g, "GPU", fonts.badge, gpu, rect(30.0, y + 1.0, 33.0, 17.0), false);
    draw_text(g, "CPU", fonts.badge, cpu, rect(30.0, y + 18.0, 33.0, 17.0), false);
    draw_text(g, "60 s", fonts.sub, pal.text_sec, rect(w - 48.0, y + 9.0, 34.0, 18.0), true);

    if !history.samples.iter().any(|s| s.gpu_c.is_some() || s.cpu_c.is_some()) {
        draw_text(g, "Chưa có dữ liệu nhiệt độ", fonts.sub, pal.text_sec, plot, false);
        return;
    }
    let limits = bounds(history);
    for step in [0.0, 0.5, 1.0] {
        let line_y = (plot.Y + plot.Height * step).round();
        fill_rects(g, &[rect(plot.X, line_y, plot.Width, 1.0)], pal.divider);
    }
    let mut saved = 0;
    GdipSaveGraphics(g, &mut saved);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    for (color, dashed) in [(cpu, false), (gpu, true)] {
        let mut pen = null_mut();
        if GdipCreatePen1(color, 1.6, UnitPixel, &mut pen) != GdipOk {
            continue;
        }
        if dashed {
            GdipSetPenDashStyle(pen, DashStyleDash);
        }
        let value: fn(&ThermalSample) -> Option<f64> =
            if dashed { |s| s.gpu_c } else { |s| s.cpu_c };
        segments(history, plot, limits, value, |points, current| {
            if points.len() > 1 {
                GdipDrawLines(g, pen, points.as_ptr(), points.len() as i32);
            }
            if points.len() == 1 || current {
                let p = points.last().unwrap();
                fill_rects(g, &[rect(p.X - 1.8, p.Y - 1.8, 3.6, 3.6)], color);
            }
        });
        GdipDeletePen(pen);
    }
    GdipRestoreGraphics(g, saved);
}

#[cfg(test)]
pub(super) fn fixture() -> ThermalHistory {
    let mut h = ThermalHistory::default();
    for i in 0..=40 {
        h.observe(&crate::types::RawSensorTick {
            ts: 100_000 + i * 1500,
            cpu_temp_source: Some(CpuTempSource::ShmIntelMsr),
            cpu_temp_age_ms: Some(300),
            gpu_temp_source: Some(GpuTempSource::Nvml),
            cpu_temp_c: [65., 63., 65., 60., 72., 66., 62., 61.][i as usize % 8],
            gpu_temp_c: match i {
                13..=15 => 0.0,
                28 => 57.0,
                _ => [71., 72., 78., 79., 76., 74., 73., 71.][i as usize % 8],
            },
            ..Default::default()
        });
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game_preview() -> HudRenderData {
        let mut tracker = crate::hud::HudSceneTracker::new();
        tracker.trigger_preview(HudSceneKind::Game, 160_000, "freedom", "high", 144, Some("Test"));
        let snapshot = crate::types::LiveSnapshot {
            ts: 160_000, thermal_history: fixture(),
            cpu_temp_c: 65., gpu_temp_c: 71.,
            cpu_temp_source: Some(CpuTempSource::ShmIntelMsr),
            cpu_temp_age_ms: Some(300), gpu_temp_source: Some(GpuTempSource::Nvml),
            ..Default::default()
        };
        let mut data = crate::build_hud_render_data(&Default::default(), Some(&snapshot), &tracker, 0.);
        assert_eq!(data.scene, HudSceneKind::Game);
        assert_eq!(data.thermal_history.samples.len(), 41);
        assert_eq!(data.thermal_history.samples.back().unwrap().gpu_c, Some(data.gpu_temp_c));
        data.banner = None;
        data.visible = true;
        data.expanded = false;
        data.width = 340;
        data
    }

    #[test]
    #[ignore = "runs the native HWND pump on a private, non-input Windows desktop"]
    fn isolated_game_window() {
        use std::time::Duration;
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
        #[link(name = "user32")]
        extern "system" {
            fn CreateDesktopW(name: *const u16, device: usize, mode: usize, flags: u32,
                              access: u32, security: usize) -> isize;
            fn SetThreadDesktop(desktop: isize) -> i32;
            fn CloseDesktop(desktop: isize) -> i32;
        }
        let name = to_wide(&format!("WattPulsePreview-{}", std::process::id()));
        // READOBJECTS | CREATEWINDOW | WRITEOBJECTS. Never request SWITCHDESKTOP.
        let desktop = unsafe { CreateDesktopW(name.as_ptr(), 0, 0, 0, 0x83, 0) };
        assert_ne!(desktop, 0, "{}", std::io::Error::last_os_error());
        let result = thread::spawn(move || unsafe {
            assert_ne!(SetThreadDesktop(desktop), 0);
            let mut data = game_preview();
            let handle = NativeHudHandle {
                shared: Arc::new(Mutex::new(data.clone())), hwnd: Default::default(),
            };
            let (shared, hwnd) = (handle.shared.clone(), handle.hwnd.clone());
            let pump = thread::spawn(move || {
                assert_ne!(SetThreadDesktop(desktop), 0);
                run_hud_thread(shared, hwnd, Notifications::default(), Arc::new(|_| {}));
            });
            let check = |width: i32, height: i32| {
                let scale = query_dpi_scale();
                for _ in 0..150 {
                    thread::sleep(Duration::from_millis(20));
                    let hwnd = HWND(*handle.hwnd.lock().unwrap() as *mut _);
                    let mut r = RECT::default();
                    if !hwnd.0.is_null() && IsWindowVisible(hwnd).as_bool()
                        && GetWindowRect(hwnd, &mut r).is_ok()
                        && r.right - r.left == (width as f32 * scale).round() as i32
                        && r.bottom - r.top == (height as f32 * scale).round() as i32 {
                        assert_ne!(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0, 0);
                        println!("Game HUD {}x{} px", r.right - r.left, r.bottom - r.top);
                        return true;
                    }
                }
                false
            };
            let compact = check(340, 194);
            data.width = 412;
            data.expanded = true;
            handle.update(data);
            let expanded = check(412, 290);
            handle.shutdown();
            pump.join().unwrap();
            assert!(compact && expanded);
        }).join();
        unsafe { CloseDesktop(desktop); }
        result.unwrap();
    }

    #[test]
    fn game_chart_preserves_steps_time_gaps_and_isolated_readings() {
        let mut h = ThermalHistory::default();
        for (ts, gpu_c) in [(1000, Some(78.0)), (1250, Some(64.0)), (1500, None),
                            (1750, Some(62.0)), (61_000, Some(74.0))] {
            h.samples.push_back(ThermalSample { ts, cpu_c: None, gpu_c });
        }
        let mut runs = vec![];
        segments(&h, rect(0., 0., 600., 80.), bounds(&h), |s| s.gpu_c, |p, live| {
            runs.push((p.iter().map(|p| (p.X, p.Y)).collect::<Vec<_>>(), live));
        });
        assert_eq!(runs, vec![
            (vec![(0., 22.), (2.5, 36.)], false),
            (vec![(7.5, 38.)], false),
            (vec![(600., 26.)], true),
        ]);
        segments(&h, rect(0., 0., 600., 80.), bounds(&h), |s| s.cpu_c, |_, _| panic!());
    }

    #[test]
    fn chart_has_room_in_both_game_layouts_and_no_refresh_timer() {
        assert_eq!(HudSceneKind::Game.base_height_dip(false), 194);
        assert_eq!(HudSceneKind::Game.base_height_dip(true), 290);
        assert_eq!(HudSceneKind::Render.base_height_dip(false), 154);
        for expanded in [false, true] {
            let data = HudRenderData { expanded, ..game_preview() };
            let shared = Arc::new(Mutex::new(data.clone()));
            let st = HudWndState::new(shared, Arc::new(|_| {}), &data, 1.0, 0, 0);
            assert_eq!(st.next_paint_ms(&data, Instant::now()), 0);
        }
    }
}
