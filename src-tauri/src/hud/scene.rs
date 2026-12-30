//! Workload-adaptive HUD scene state machine, Dynamic Island banner generator,
//! and pure color/easing animation primitives.

use super::mascot::is_video_editor;
use crate::app_catalog::{canonicalize_app_identity, CanonicalAppIdentity};
use crate::automation::{get_mode_meta, resolve_boost_app_name, BoostTransitionEvent};
use crate::types::{AppLiveMetric, AppSettings, LiveSnapshot, RawSensorTick};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudSceneKind {
    Standard,
    Game,
    Render,
    Video,
}

pub const GAME_CHART_DIP: i32 = 42;

impl HudSceneKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Game => "game",
            Self::Render => "render",
            Self::Video => "video",
        }
    }

    pub fn from_str_opt(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "standard" | "normal" => Some(Self::Standard),
            "game" | "gaming" => Some(Self::Game),
            "render" | "creative" | "workstation" | "edit" => Some(Self::Render),
            "video" | "cinema" => Some(Self::Video),
            _ => None,
        }
    }

    pub fn accent_argb(self, mode_accent_argb: u32) -> u32 {
        match self {
            Self::Standard => mode_accent_argb,
            Self::Game => 0xFFFF8A1F,
            Self::Render => 0xFF8B5CF6,
            Self::Video => 0xFF38BDF8,
        }
    }

    pub fn secondary_accent_argb(self, mode_accent_argb: u32) -> u32 {
        match self {
            Self::Standard => match mode_accent_argb {
                0xFFFF9F0A => 0xFFFF5E3A,
                0xFF30D158 => 0xFF38BDF8,
                0xFF38BDF8 => 0xFF0A84FF,
                _ => 0xFF38BDF8,
            },
            Self::Game => 0xFFFF453A,
            Self::Render => 0xFF38BDF8,
            Self::Video => 0xFF0A84FF,
        }
    }

    pub fn base_height_dip(self, expanded: bool) -> i32 {
        match (self, expanded) {
            (Self::Standard, false) => 124,
            (Self::Standard, true) => 220,
            (Self::Game, false) => 152 + GAME_CHART_DIP,
            (Self::Game, true) => 248 + GAME_CHART_DIP,
            (Self::Render, false) => 154,
            (Self::Render, true) => 250,
            (Self::Video, false) => 122,
            (Self::Video, true) => 218,
        }
    }
}

/// Use a real matching app when possible, but keep the two workstation demos distinct.
pub fn preview_target<'a>(id: &str, apps: &'a [AppLiveMetric]) -> (HudSceneKind, Option<&'a str>) {
    let scene = HudSceneKind::from_str_opt(id).unwrap_or(HudSceneKind::Standard);
    let editing = id.trim().eq_ignore_ascii_case("edit");
    let category = match scene {
        HudSceneKind::Game => "game",
        HudSceneKind::Render => "creative",
        HudSceneKind::Video => "media",
        HudSceneKind::Standard => return (scene, None),
    };
    let app = apps.iter()
        .filter(|a| a.category.as_deref() == Some(category) && !a.name.trim().is_empty())
        .map(|a| a.name.as_str())
        .find(|name| scene != HudSceneKind::Render || is_video_editor(name) == editing)
        .or(editing.then_some("Dựng video"));
    (scene, app)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HudBannerNotice {
    pub seq: u64,
    pub scene: HudSceneKind,
    pub accent_argb: u32,
    pub secondary_argb: u32,
    pub badge: String,
    pub title: String,
    pub subtitle: String,
    pub duration_ms: u32,
}

#[derive(Debug, Clone)]
pub struct HudSceneResolution {
    pub scene: HudSceneKind,
    pub scene_app_name: String,
    #[allow(dead_code)]
    pub banner: Option<HudBannerNotice>,
    #[allow(dead_code)]
    pub preview_active: bool,
}

pub fn scene_from_boost_reason(reason: &str) -> HudSceneKind {
    if reason.starts_with("Game") {
        HudSceneKind::Game
    } else if reason.starts_with("Render") {
        HudSceneKind::Render
    } else if reason.starts_with("Video") {
        HudSceneKind::Video
    } else {
        HudSceneKind::Render
    }
}

fn is_foreground(raw: &RawSensorTick, app: &AppLiveMetric) -> bool {
    app.is_foreground
        || (!raw.foreground_app_key.is_empty()
            && app.app_key.eq_ignore_ascii_case(&raw.foreground_app_key))
}

fn foreground_workload(
    raw: &RawSensorTick,
    identity: Option<&CanonicalAppIdentity>,
    app: Option<&AppLiveMetric>,
) -> Option<(HudSceneKind, String)> {
    let fallback = app.filter(|_| identity.is_none()).and_then(|a| {
        canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
    });
    let identity = identity.or(fallback.as_ref());
    let scene = if identity.is_some_and(|c| c.is_render_creative)
        || app.is_some_and(|a| a.category.as_deref() == Some("creative"))
    {
        HudSceneKind::Render
    } else if identity.is_some_and(|c| {
        (c.is_video_player && (raw.is_fullscreen_app || raw.gpu_video_decode_pct >= 5.0))
            || (c.is_browser && raw.is_fullscreen_app && raw.gpu_video_decode_pct >= 10.0)
    }) {
        HudSceneKind::Video
    } else {
        return None;
    };
    let name = app
        .map(|a| a.name.as_str())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| identity.map(|c| c.name.as_str()))
        .unwrap_or_default();
    Some((scene, name.to_string()))
}

fn boosted_workload(
    raw: &RawSensorTick,
    reason: &str,
    fallback_name: impl FnOnce() -> String,
) -> (HudSceneKind, String) {
    if reason == "Game / 3D" {
        let identity = canonicalize_app_identity(&raw.foreground_app_key, None, None);
        let app = raw.apps.iter().find(|a| is_foreground(raw, a));
        if let Some(workload) = foreground_workload(raw, identity.as_ref(), app) {
            return workload;
        }
    }
    (scene_from_boost_reason(reason), fallback_name())
}

/// Pure instant detector for what workload scene best fits the current process & telemetry.
pub fn detect_raw_workload_scene(
    raw: &RawSensorTick,
    snap: &LiveSnapshot,
) -> (HudSceneKind, String) {
    let fg_key = raw.foreground_app_key.to_lowercase();
    let fg_canon = canonicalize_app_identity(&fg_key, None, None);

    // Classify only eligible apps and share the catalog lookup between both scores.
    // Keep the foreground metric even below the thresholds for editor/video detection.
    let mut foreground = None;
    let mut game = None;
    let mut creative = None;
    for app in &raw.apps {
        if foreground.is_none() && is_foreground(raw, app) {
            foreground = Some(app);
        }
        let active = app.is_foreground || app.watts >= 15.0;
        let game_candidate = active || app.gpu_pct >= 8.0;
        let creative_candidate = active || app.cpu_pct >= 12.0 || app.gpu_pct >= 12.0;
        if !game_candidate && !creative_candidate {
            continue;
        }

        let category = app.category.as_deref();
        // An explicit active game outranks any creative classification.
        let known_game = game_candidate && category == Some("game");
        let identity = if known_game || (!game_candidate && category == Some("creative")) {
            None
        } else {
            canonicalize_app_identity(&app.app_key, Some(&app.name), Some(&app.exe_name))
        };
        let priority = if app.is_foreground { 1000.0 } else { 0.0 };
        if game_candidate && (known_game || identity.as_ref().is_some_and(|c| c.is_game)) {
            keep_best(&mut game, app, priority + app.gpu_pct * 4.0 + app.watts);
        } else if creative_candidate
            && (category == Some("creative")
                || identity.as_ref().is_some_and(|c| c.is_render_creative))
        {
            keep_best(&mut creative, app, priority + app.watts + app.cpu_pct + app.gpu_pct);
        }
    }

    // 1. Known games take priority.
    if let Some((game, _)) = game {
        return (HudSceneKind::Game, game.name.clone());
    }
    if let Some(ref c) = fg_canon {
        if c.is_game
            && (raw.gpu_util_pct >= 12.0 || raw.gpu_watts >= 25.0 || raw.is_fullscreen_app)
        {
            return (HudSceneKind::Game, c.name.clone());
        }
    }
    // 2. High GPU usage alone cannot distinguish 3D games from editors or video playback.
    if let Some(workload) = foreground_workload(raw, fg_canon.as_ref(), foreground) {
        return workload;
    }
    if (raw.is_fullscreen_app && (raw.gpu_watts >= 45.0 || raw.gpu_util_pct >= 35.0))
        || (raw.gpu_util_pct >= 62.0 && raw.gpu_watts >= 65.0 && raw.user_active)
    {
        let name = snap
            .apps
            .iter()
            .find(|a| a.is_foreground)
            .map(|a| a.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Game / 3D".into());
        return (HudSceneKind::Game, name);
    }

    // 3. Background creative apps and heavy workstation compute
    if let Some((creative, _)) = creative {
        return (HudSceneKind::Render, creative.name.clone());
    }
    if raw.gpu_video_encode_pct >= 25.0 || raw.cpu_util_pct >= 75.0 || raw.gpu_util_pct >= 75.0 {
        let heavy_app = snap
            .apps
            .iter()
            .find(|a| a.app_key != "windows-system" && a.app_key != "wattpulse")
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Tác vụ nặng".into());
        return (HudSceneKind::Render, heavy_app);
    }

    let top = snap
        .apps
        .first()
        .map(|a| a.name.clone())
        .unwrap_or_default();
    (HudSceneKind::Standard, top)
}

fn keep_best<'a>(best: &mut Option<(&'a AppLiveMetric, f64)>, app: &'a AppLiveMetric, score: f64) {
    // Match max_by: the last app wins ties and incomparable scores.
    if !best.is_some_and(|(_, previous)| previous > score) {
        *best = Some((app, score));
    }
}

fn short_plan_label(plan: &str) -> &'static str {
    match plan {
        "high" => "High Perf",
        "saver" => "Power Saver",
        _ => "Balanced",
    }
}

pub fn mode_accent_argb(mode: &str) -> u32 {
    match mode {
        "freedom" => 0xFFFF9F0A,
        "eco" => 0xFF30D158,
        "ultra" => 0xFF38BDF8,
        _ => 0xFF0A84FF,
    }
}

/// Tracks adaptive HUD scene hysteresis, preview overrides, and Dynamic Island notifications.
pub struct HudSceneTracker {
    current_scene: HudSceneKind,
    current_app_name: String,
    candidate_scene: Option<HudSceneKind>,
    candidate_since_ms: i64,
    last_non_standard_ms: i64,

    preview_scene: Option<(HudSceneKind, String)>,
    preview_mode: Option<String>,
    preview_until_ms: i64,

    banner_seq: u64,
    latest_banner: Option<HudBannerNotice>,
}

impl Default for HudSceneTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl HudSceneTracker {
    pub fn new() -> Self {
        Self {
            current_scene: HudSceneKind::Standard,
            current_app_name: String::new(),
            candidate_scene: None,
            candidate_since_ms: 0,
            last_non_standard_ms: 0,
            preview_scene: None,
            preview_mode: None,
            preview_until_ms: 0,
            banner_seq: 0,
            latest_banner: None,
        }
    }

    pub fn current_scene(&self) -> HudSceneKind {
        self.preview_scene.as_ref().map_or(self.current_scene, |p| p.0)
    }

    pub fn current_app_name(&self) -> &str {
        self.preview_scene.as_ref().map_or(&self.current_app_name, |p| &p.1)
    }

    pub fn latest_banner(&self) -> Option<&HudBannerNotice> {
        self.latest_banner.as_ref()
    }

    fn emit_banner(
        &mut self,
        scene: HudSceneKind,
        accent_argb: u32,
        secondary_argb: u32,
        badge: impl Into<String>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        duration_ms: u32,
    ) -> HudBannerNotice {
        self.banner_seq += 1;
        let notice = HudBannerNotice {
            seq: self.banner_seq,
            scene,
            accent_argb,
            secondary_argb,
            badge: badge.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            duration_ms,
        };
        self.latest_banner = Some(notice.clone());
        notice
    }

    pub fn preview_mode(&self) -> Option<&str> {
        self.preview_mode.as_deref()
    }

    pub fn preview_id(&self) -> Option<&str> {
        let (scene, app) = self.preview_scene.as_ref()?;
        match scene {
            HudSceneKind::Standard => self.preview_mode(),
            HudSceneKind::Render if is_video_editor(app) => Some("edit"),
            _ => Some(scene.as_str()),
        }
    }

    fn clear_preview(&mut self) {
        self.preview_scene = None;
        self.preview_mode = None;
        self.preview_until_ms = 0;
    }

    // Only the artwork changes. The selected and effective power modes, plan
    // and live telemetry must continue reporting the actual system state.
    pub fn preview_power_art(&mut self, mode: &str, now_ms: i64) {
        self.preview_mode = Some(mode.into());
        self.preview_scene = Some((HudSceneKind::Standard, String::new()));
        self.preview_until_ms = now_ms + 10_000;
        let accent = mode_accent_argb(mode);
        self.emit_banner(
            HudSceneKind::Standard, accent, accent, "XEM THỬ",
            get_mode_meta(mode).name, "Giữ nguyên chế độ nguồn", 10_000,
        );
    }

    /// Triggers an immediate live preview of any HUD scene (from Settings) using real telemetry.
    pub fn trigger_preview(
        &mut self,
        scene: HudSceneKind,
        now_ms: i64,
        mode_id: &str,
        plan: &str,
        hz: u32,
        top_app: Option<&str>,
    ) -> HudSceneResolution {
        self.clear_preview();
        let mode_accent = mode_accent_argb(mode_id);
        let accent = scene.accent_argb(mode_accent);
        let secondary = scene.secondary_accent_argb(mode_accent);
        let hz_tag = if hz >= 48 {
            format!(" · {hz} Hz")
        } else {
            String::new()
        };

        if scene == HudSceneKind::Standard {
            let meta = get_mode_meta(mode_id);
            let banner = self.emit_banner(
                HudSceneKind::Standard,
                mode_accent,
                HudSceneKind::Standard.secondary_accent_argb(mode_accent),
                "KẾT THÚC",
                format!("Chế độ {}", meta.name),
                format!("{}{}", short_plan_label(plan), hz_tag),
                3200,
            );
            return HudSceneResolution {
                scene: self.current_scene,
                scene_app_name: self.current_app_name.clone(),
                banner: Some(banner),
                preview_active: false,
            };
        }

        let (badge, title, app_lbl, sub) = match scene {
            HudSceneKind::Game => (
                "XEM THỬ",
                "Chơi game",
                top_app.filter(|s| !s.is_empty()).unwrap_or("Trò chơi"),
                format!("Theo dõi GPU & CPU{}", hz_tag),
            ),
            HudSceneKind::Render if top_app.is_some_and(is_video_editor) => (
                "XEM THỬ",
                "Dựng video",
                top_app.unwrap_or("Dựng video"),
                format!("Theo dõi CPU · GPU · RAM{}", hz_tag),
            ),
            HudSceneKind::Render => (
                "XEM THỬ",
                "Render",
                top_app.filter(|s| !s.is_empty()).unwrap_or("Xử lý đồ họa & Render"),
                format!("Theo dõi CPU · GPU · RAM{}", hz_tag),
            ),
            HudSceneKind::Video => (
                "XEM THỬ",
                "Xem video",
                top_app.filter(|s| !s.is_empty()).unwrap_or("Trình phát video"),
                format!("Giao diện tối giản · Mượt khung hình{}", hz_tag),
            ),
            HudSceneKind::Standard => unreachable!(),
        };

        self.preview_scene = Some((scene, app_lbl.to_string()));
        self.preview_until_ms = now_ms + 10_000;
        let banner = self.emit_banner(scene, accent, secondary, badge, title, sub, 10_000);
        HudSceneResolution {
            scene,
            scene_app_name: app_lbl.to_string(),
            banner: Some(banner),
            preview_active: true,
        }
    }

    /// Emits a Dynamic Island mode-switch banner when the user manually picks a power mode.
    pub fn on_manual_mode_change(
        &mut self,
        mode_id: &str,
        cancelled_boost: bool,
        plan: &str,
        hz: u32,
    ) -> HudBannerNotice {
        self.clear_preview();
        let meta = get_mode_meta(mode_id);
        let accent = mode_accent_argb(mode_id);
        let secondary = HudSceneKind::Standard.secondary_accent_argb(accent);
        let hz_tag = if hz >= 48 {
            format!(" · {hz} Hz")
        } else {
            String::new()
        };

        if cancelled_boost {
            // Also drop back to standard scene immediately if user cancelled Auto-Boost
            self.current_scene = HudSceneKind::Standard;
            self.candidate_scene = None;
            return self.emit_banner(
                HudSceneKind::Standard,
                accent,
                secondary,
                "ĐÃ TẮT AUTO-BOOST",
                format!("Chế độ {}", meta.name),
                format!("Giữ {} đến khi đóng tác vụ{}", short_plan_label(plan), hz_tag),
                3800,
            );
        }

        let desc = match mode_id {
            "freedom" => "Mở toàn bộ công suất hệ thống",
            "eco" => "Giảm điện năng tiêu thụ hằng ngày",
            "ultra" => "Tiết kiệm tối đa & tạm dừng app nền",
            _ => "Tự cân bằng hiệu năng & tiết kiệm",
        };
        self.emit_banner(
            HudSceneKind::Standard,
            accent,
            secondary,
            "CHẾ ĐỘ NGUỒN",
            format!("Đã chuyển sang {}", meta.name),
            format!("{} · {}{}", short_plan_label(plan), desc, hz_tag),
            3200,
        )
    }

    /// Updates adaptive HUD scene & produces Dynamic Island notifications on live telemetry ticks.
    pub fn observe_tick(
        &mut self,
        raw: &RawSensorTick,
        snap: &LiveSnapshot,
        settings: &AppSettings,
        boost_transition: Option<&BoostTransitionEvent>,
    ) -> HudSceneResolution {
        let now_ms = raw.ts;
        let auto = snap.automation.as_ref();
        let effective_mode = auto
            .map(|a| a.effective_mode.as_str())
            .unwrap_or(settings.power_automation.active_mode.as_str());
        let plan = auto
            .map(|a| a.active_power_plan.as_str())
            .unwrap_or(raw.active_power_plan.as_str());
        let hz = auto
            .map(|a| a.current_refresh_hz)
            .unwrap_or(raw.current_refresh_hz);
        let hz_tag = if hz >= 48 {
            format!(" · {hz} Hz")
        } else {
            String::new()
        };

        // 1. Respect active Settings preview window until it expires
        if let Some((prev, app_name)) = &self.preview_scene {
            if now_ms < self.preview_until_ms {
                return HudSceneResolution {
                    scene: *prev,
                    scene_app_name: app_name.clone(),
                    banner: self.latest_banner.clone(),
                    preview_active: true,
                };
            }
            self.clear_preview();
        }

        // 2. Explicit Auto-Boost state transition takes priority & immediately emits Dynamic Island banner
        if let Some(ev) = boost_transition {
            match ev {
                BoostTransitionEvent::Activated { reason, app_name } => {
                    let (target, app_name) = boosted_workload(raw, reason, || app_name.clone());
                    self.current_scene = target;
                    self.current_app_name = app_name.clone();
                    self.candidate_scene = None;
                    self.last_non_standard_ms = now_ms;

                    let mode_accent = mode_accent_argb(effective_mode);
                    let accent = target.accent_argb(mode_accent);
                    let secondary = target.secondary_accent_argb(mode_accent);
                    let (badge, title) = match target {
                        HudSceneKind::Game => ("GAME MODE", "Auto-Boost · Đã bật"),
                        HudSceneKind::Render => ("RENDER BOOST", "Auto-Boost · Hiệu năng tối đa"),
                        HudSceneKind::Video => ("VIDEO BOOST", "Auto-Boost · Mượt khung hình"),
                        HudSceneKind::Standard => ("AUTO-BOOST", "Đã nâng hiệu năng"),
                    };
                    let subtitle = format!("{app_name} · {}{}", short_plan_label(plan), hz_tag);
                    let banner =
                        self.emit_banner(target, accent, secondary, badge, title, subtitle, 4800);
                    return HudSceneResolution {
                        scene: target,
                        scene_app_name: app_name,
                        banner: Some(banner),
                        preview_active: false,
                    };
                }
                BoostTransitionEvent::Deactivated {
                    prev_reason,
                    returned_mode,
                } => {
                    let prev_scene = if prev_reason == "Game / 3D" {
                        self.current_scene
                    } else {
                        scene_from_boost_reason(prev_reason)
                    };
                    self.current_scene = HudSceneKind::Standard;
                    self.candidate_scene = None;
                    let meta = get_mode_meta(returned_mode);
                    let accent = mode_accent_argb(returned_mode);
                    let secondary = HudSceneKind::Standard.secondary_accent_argb(accent);
                    let badge = match prev_scene {
                        HudSceneKind::Game => "THOÁT GAME MODE",
                        HudSceneKind::Render => "HOÀN TẤT RENDER",
                        HudSceneKind::Video => "THOÁT CHẾ ĐỘ VIDEO",
                        HudSceneKind::Standard => "HOÀN TẤT AUTO-BOOST",
                    };
                    let banner = self.emit_banner(
                        HudSceneKind::Standard,
                        accent,
                        secondary,
                        badge,
                        format!("Trả về chế độ {}", meta.name),
                        format!("{}{}", meta.windows_plan_label, hz_tag),
                        3600,
                    );
                    return HudSceneResolution {
                        scene: HudSceneKind::Standard,
                        scene_app_name: self.current_app_name.clone(),
                        banner: Some(banner),
                        preview_active: false,
                    };
                }
            }
        }

        // 3. Ongoing Auto-Boost locks the HUD scene cleanly to the boosted workload
        if let Some(a) = auto {
            if a.game_boost_active {
                if let Some(ref reason) = a.boost_reason {
                    let (locked_scene, app_name) =
                        boosted_workload(raw, reason, || resolve_boost_app_name(raw, reason));
                    self.current_scene = locked_scene;
                    self.current_app_name = app_name.clone();
                    self.last_non_standard_ms = now_ms;
                    return HudSceneResolution {
                        scene: locked_scene,
                        scene_app_name: app_name,
                        banner: self.latest_banner.clone(),
                        preview_active: false,
                    };
                }
            }
        }

        // 4. Context-adaptive workload detection even when user is in Tự do or manually overrode Auto-Boost
        let (detected_scene, detected_app) = detect_raw_workload_scene(raw, snap);
        if detected_scene != HudSceneKind::Standard {
            self.last_non_standard_ms = now_ms;
            if self.current_scene == detected_scene {
                self.candidate_scene = None;
                if !detected_app.is_empty() {
                    self.current_app_name = detected_app;
                }
            } else {
                if self.candidate_scene != Some(detected_scene) {
                    self.candidate_scene = Some(detected_scene);
                    self.candidate_since_ms = now_ms;
                }
                // Enter adaptive Game/Render/Video HUD after 3s continuous workload
                if now_ms - self.candidate_since_ms >= 3_000 {
                    self.current_scene = detected_scene;
                    self.current_app_name = detected_app.clone();
                    self.candidate_scene = None;

                    let mode_accent = mode_accent_argb(effective_mode);
                    let accent = detected_scene.accent_argb(mode_accent);
                    let secondary = detected_scene.secondary_accent_argb(mode_accent);
                    let (badge, title) = match detected_scene {
                        HudSceneKind::Game => ("GAME MODE", "Giao diện chơi game"),
                        HudSceneKind::Render => ("CHẾ ĐỘ RENDER", "Phát hiện tác vụ nặng"),
                        HudSceneKind::Video => ("CHẾ ĐỘ VIDEO", "Video toàn màn hình"),
                        HudSceneKind::Standard => ("WATTPULSE", "Chế độ thường"),
                    };
                    let subtitle =
                        format!("{} · {}{}", detected_app, short_plan_label(plan), hz_tag);
                    self.emit_banner(
                        detected_scene,
                        accent,
                        secondary,
                        badge,
                        title,
                        subtitle,
                        4200,
                    );
                }
            }
        } else {
            self.candidate_scene = None;
            let scene_app_still_open = !self.current_app_name.is_empty()
                && raw
                    .apps
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(&self.current_app_name));
            let exit_grace_ms = if scene_app_still_open { 6_000 } else { 3_000 };
            if self.current_scene != HudSceneKind::Standard
                && now_ms - self.last_non_standard_ms >= exit_grace_ms
            {
                self.current_scene = HudSceneKind::Standard;
                self.current_app_name = detected_app;
            } else if self.current_scene == HudSceneKind::Standard {
                self.current_app_name = detected_app;
            }
        }

        HudSceneResolution {
            scene: self.current_scene,
            scene_app_name: self.current_app_name.clone(),
            banner: self.latest_banner.clone(),
            preview_active: false,
        }
    }
}

// ============================================================================
// Pure Animation Easing, Color Blending & Dynamic Island Envelope Math
// ============================================================================

pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// Gentle iOS Dynamic Island spring-like overshoot (~4% peak, settles smoothly to 1.0).
pub fn ease_out_back_soft(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    let c1 = 0.85_f32;
    let c3 = c1 + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + c1 * (x - 1.0).powi(2)
}

pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn lerp_argb(c0: u32, c1: u32, t: f32) -> u32 {
    let f = t.clamp(0.0, 1.0);
    let ch = |shift: u32| -> u32 {
        let a = ((c0 >> shift) & 0xFF) as f32;
        let b = ((c1 >> shift) & 0xFF) as f32;
        (a + (b - a) * f).round().clamp(0.0, 255.0) as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

pub fn with_alpha(argb: u32, alpha: u8) -> u32 {
    ((alpha as u32) << 24) | (argb & 0x00FF_FFFF)
}

pub fn thermal_color_argb(temp_c: f64, light_theme: bool) -> u32 {
    if temp_c <= 0.5 {
        return if light_theme { 0xFF6E6E78 } else { 0xFF8E8E98 };
    }
    if temp_c >= 81.0 {
        if light_theme { 0xFFDC2626 } else { 0xFFFF453A }
    } else if temp_c >= 68.0 {
        if light_theme { 0xFFC26B00 } else { 0xFFFF9F0A }
    } else if light_theme {
        0xFF15803D
    } else {
        0xFF30D158
    }
}

/// Computes Dynamic Island notification animation state at `elapsed_ms` out of `duration_ms`.
/// Returns `(height_factor, content_alpha, remaining_progress, shimmer_pos)`.
pub fn banner_envelope(elapsed_ms: u32, duration_ms: u32) -> (f32, f32, f32, f32) {
    let dur = duration_ms.max(1200) as f32;
    let el = elapsed_ms as f32;
    if el >= dur {
        return (0.0, 0.0, 0.0, 1.5);
    }

    let enter_ms = 360.0_f32;
    let exit_ms = 380.0_f32;
    let remaining = (1.0 - el / dur).clamp(0.0, 1.0);
    // Single smooth sheen pass across the banner during 180..1180ms
    let shimmer_pos = if el >= 180.0 && el <= 1220.0 {
        ease_out_cubic((el - 180.0) / 1040.0)
    } else {
        -1.0
    };

    if el < enter_ms {
        let p = el / enter_ms;
        let h = ease_out_back_soft(p).clamp(0.0, 1.05);
        let alpha = ease_out_cubic((p * 1.35).clamp(0.0, 1.0));
        (h, alpha, remaining, shimmer_pos)
    } else if el > dur - exit_ms {
        let p = (el - (dur - exit_ms)) / exit_ms;
        let inv = 1.0 - ease_in_out_cubic(p);
        (inv, inv, remaining, shimmer_pos)
    } else {
        (1.0, 1.0, remaining, shimmer_pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::AutomationLiveState;

    #[test]
    fn power_previews_expire_and_yield_to_real_mode_changes() {
        let mut tracker = HudSceneTracker::new();
        let settings = AppSettings::default();
        for id in ["balanced", "eco", "ultra", "freedom"] {
            tracker.preview_power_art(id, 1000);
            assert_eq!(tracker.preview_mode(), Some(id));
            assert_eq!(tracker.preview_id(), Some(id));
            let tick = |ts| RawSensorTick { ts, ..Default::default() };
            assert!(tracker.observe_tick(&tick(10_999), &LiveSnapshot::default(), &settings, None).preview_active);
            assert!(!tracker.observe_tick(&tick(11_000), &LiveSnapshot::default(), &settings, None).preview_active);
            assert_eq!(tracker.preview_mode(), None);
        }
        tracker.preview_power_art("ultra", 20_000);
        tracker.on_manual_mode_change("eco", false, "saver", 60);
        assert_eq!(tracker.preview_mode(), None);
        tracker.preview_power_art("freedom", 30_000);
        tracker.trigger_preview(HudSceneKind::Game, 31_000, "balanced", "balanced", 60, None);
        assert_eq!(tracker.preview_mode(), None);
        assert_eq!(tracker.current_scene(), HudSceneKind::Game);
    }

    #[test]
    fn edit_and_render_previews_select_different_sprites_with_or_without_open_apps() {
        use super::super::HudMascot;
        let apps = ["CapCut", "Blender"].map(|name| AppLiveMetric {
            name: name.into(),
            category: Some("creative".into()),
            ..Default::default()
        });
        let mut tracker = HudSceneTracker::new();
        for open in [&apps[..], &[]] {
            for (id, expected) in [("edit", HudMascot::Edit), ("render", HudMascot::Render)] {
                let (scene, app) = preview_target(id, open);
                assert_eq!(scene, HudSceneKind::Render);
                tracker.trigger_preview(scene, 1_000, "eco", "saver", 60, app);
                assert_eq!(tracker.preview_id(), Some(id));
                let during = tracker.observe_tick(
                    &RawSensorTick { ts: 2_000, ..Default::default() },
                    &LiveSnapshot::default(), &AppSettings::default(), None,
                );
                assert_eq!(during.scene_app_name, tracker.current_app_name());
                assert_eq!(HudMascot::for_scene(during.scene, "eco", &during.scene_app_name), expected);
            }
        }
    }

    #[test]
    fn foreground_workload_wins_over_generic_gpu_detection_and_boost() {
        let settings = AppSettings::default();
        let snap = LiveSnapshot {
            automation: Some(AutomationLiveState {
                game_boost_active: true,
                boost_reason: Some("Game / 3D".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let activation = BoostTransitionEvent::Activated {
            reason: "Game / 3D".into(),
            app_name: "Game / 3D".into(),
        };
        for (key, name, decode, scene, badge) in [
            ("premiere", "Adobe Premiere Pro", 0.0, HudSceneKind::Render, "RENDER BOOST"),
            ("blender", "Blender", 0.0, HudSceneKind::Render, "RENDER BOOST"),
            ("vlc", "VLC Media Player", 0.0, HudSceneKind::Video, "VIDEO BOOST"),
            ("chrome", "Google Chrome", 10.0, HudSceneKind::Video, "VIDEO BOOST"),
            ("chrome", "Google Chrome", 0.0, HudSceneKind::Game, "GAME MODE"),
        ] {
            let raw = RawSensorTick {
                ts: 10_000,
                foreground_app_key: key.into(),
                is_fullscreen_app: true,
                gpu_util_pct: 90.0,
                gpu_video_decode_pct: decode,
                apps: vec![AppLiveMetric {
                    app_key: key.into(),
                    name: name.into(),
                    is_foreground: true,
                    ..Default::default()
                }],
                ..Default::default()
            };
            assert_eq!(detect_raw_workload_scene(&raw, &snap).0, scene);
            let mut tracker = HudSceneTracker::new();
            let active = tracker.observe_tick(&raw, &snap, &settings, Some(&activation));
            assert_eq!(active.scene, scene);
            let banner = active.banner.unwrap();
            assert_eq!(banner.scene, scene);
            assert_eq!(banner.badge, badge);
            if scene != HudSceneKind::Game {
                assert_eq!(active.scene_app_name, name);
                assert!(banner.subtitle.contains(name));
            }
            let held = tracker.observe_tick(&raw, &snap, &settings, None);
            assert_eq!(held.scene, scene);
            assert_eq!(held.scene_app_name, name);
            assert_eq!(held.banner, Some(banner));
        }
    }

    #[test]
    fn workload_thresholds_keep_foreground_fallback_and_last_tie_break() {
        let metric = |key: &str, name: &str| AppLiveMetric {
            app_key: key.into(),
            name: name.into(),
            ..Default::default()
        };
        let mut raw = RawSensorTick {
            foreground_app_key: "CHROME".into(),
            apps: vec![
                metric("chrome", "Browser"),
                metric("blender", "Renderer"),
                metric("valorant", "First"),
                metric("cs2", "Second"),
            ],
            ..Default::default()
        };
        let snap = LiveSnapshot::default();
        raw.apps[1].cpu_pct = 12.0;
        raw.apps[2].gpu_pct = 7.9;
        raw.apps[3].gpu_pct = 7.9;
        assert_eq!(
            detect_raw_workload_scene(&raw, &snap),
            (HudSceneKind::Render, "Renderer".into())
        );
        raw.is_fullscreen_app = true;
        raw.gpu_video_decode_pct = 10.0;
        assert_eq!(
            detect_raw_workload_scene(&raw, &snap),
            (HudSceneKind::Video, "Browser".into())
        );
        raw.apps[2].gpu_pct = 8.0;
        raw.apps[3].gpu_pct = 8.0;
        assert_eq!(
            detect_raw_workload_scene(&raw, &snap),
            (HudSceneKind::Game, "Second".into())
        );
    }

    #[test]
    fn foreground_metric_can_identify_creative_workload_but_explicit_game_wins() {
        let raw = RawSensorTick {
            ts: 10_000,
            gpu_watts: 80.0,
            gpu_util_pct: 90.0,
            user_active: true,
            apps: vec![AppLiveMetric {
                app_key: "premiere".into(),
                name: "Premiere".into(),
                is_foreground: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let snap = LiveSnapshot::default();
        assert_eq!(
            detect_raw_workload_scene(&raw, &snap),
            (HudSceneKind::Render, "Premiere".into())
        );
        let mut tracker = HudSceneTracker::new();
        let active = tracker.observe_tick(
            &raw,
            &snap,
            &AppSettings::default(),
            Some(&BoostTransitionEvent::Activated {
                reason: "Game".into(),
                app_name: "Known game".into(),
            }),
        );
        assert_eq!(active.scene, HudSceneKind::Game);
        assert_eq!(active.scene_app_name, "Known game");
    }

    #[test]
    fn boost_activation_immediately_switches_hud_to_game_mode_with_dynamic_island_banner() {
        let mut tracker = HudSceneTracker::new();
        let settings = AppSettings::default();
        let raw = RawSensorTick {
            ts: 10_000,
            current_refresh_hz: 180,
            active_power_plan: "high".into(),
            ..Default::default()
        };
        let mut snap = LiveSnapshot::default();
        snap.automation = Some(AutomationLiveState {
            active_mode: "balanced".into(),
            effective_mode: "freedom".into(),
            game_boost_active: true,
            boost_reason: Some("Game".into()),
            active_power_plan: "high".into(),
            current_refresh_hz: 180,
            ..Default::default()
        });

        let ev = BoostTransitionEvent::Activated {
            reason: "Game".into(),
            app_name: "Zenless Zone Zero".into(),
        };
        let res = tracker.observe_tick(&raw, &snap, &settings, Some(&ev));
        assert_eq!(res.scene, HudSceneKind::Game);
        assert_eq!(res.scene_app_name, "Zenless Zone Zero");
        let banner = res.banner.expect("must emit Game Mode Dynamic Island banner");
        assert_eq!(banner.seq, 1);
        assert_eq!(banner.badge, "GAME MODE");
        assert!(banner.subtitle.contains("Zenless Zone Zero"));
        assert!(banner.subtitle.contains("180 Hz"));
    }

    #[test]
    fn manual_cancel_emits_banner_and_restores_standard_scene_immediately() {
        let mut tracker = HudSceneTracker::new();
        let settings = AppSettings::default();
        let raw = RawSensorTick {
            ts: 10_000,
            current_refresh_hz: 180,
            ..Default::default()
        };
        let snap = LiveSnapshot::default();
        let _ = tracker.observe_tick(
            &raw,
            &snap,
            &settings,
            Some(&BoostTransitionEvent::Activated {
                reason: "Game".into(),
                app_name: "Black Myth: Wukong".into(),
            }),
        );
        assert_eq!(tracker.current_scene(), HudSceneKind::Game);

        let notice = tracker.on_manual_mode_change("balanced", true, "balanced", 180);
        assert_eq!(tracker.current_scene(), HudSceneKind::Standard);
        assert_eq!(notice.badge, "ĐÃ TẮT AUTO-BOOST");
        assert!(notice.title.contains("Cân bằng"));
    }

    #[test]
    fn detects_render_workload_even_in_freedom_mode_with_hysteresis() {
        let mut tracker = HudSceneTracker::new();
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "freedom".into();

        let make_render_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "blender".into(),
            cpu_util_pct: 84.0,
            gpu_util_pct: 72.0,
            current_refresh_hz: 180,
            active_power_plan: "high".into(),
            apps: vec![AppLiveMetric {
                app_key: "blender".into(),
                name: "Blender".into(),
                exe_name: "blender.exe".into(),
                watts: 145.0,
                cpu_pct: 84.0,
                gpu_pct: 72.0,
                is_foreground: true,
                category: Some("creative".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let snap = LiveSnapshot::default();

        // First tick does not flicker immediately
        let r0 = tracker.observe_tick(&make_render_tick(1_000), &snap, &settings, None);
        assert_eq!(r0.scene, HudSceneKind::Standard);

        // After 3s sustained render workload -> smoothly enters Render HUD + emits banner
        let r1 = tracker.observe_tick(&make_render_tick(4_500), &snap, &settings, None);
        assert_eq!(r1.scene, HudSceneKind::Render);
        assert_eq!(r1.scene_app_name, "Blender");
        let banner = r1.banner.expect("render banner");
        assert_eq!(banner.badge, "CHẾ ĐỘ RENDER");

        // Preview overrides for 10s then auto-expires
        let prev = tracker.trigger_preview(HudSceneKind::Game, 5_000, "balanced", "high", 180, Some("Test"));
        assert_eq!(prev.scene, HudSceneKind::Game);
        assert!(prev.preview_active);
        let during = tracker.observe_tick(&RawSensorTick { ts: 10_000, ..Default::default() }, &snap, &settings, None);
        assert_eq!(during.scene, HudSceneKind::Game);
        let after = tracker.observe_tick(&RawSensorTick { ts: 16_000, ..Default::default() }, &snap, &settings, None);
        assert!(!after.preview_active);
    }

    #[test]
    fn animation_color_lerp_and_banner_envelope_stay_bounded() {
        assert_eq!(lerp_argb(0xFF000000, 0xFFFFFFFF, 0.0), 0xFF000000);
        assert_eq!(lerp_argb(0xFF000000, 0xFFFFFFFF, 1.0), 0xFFFFFFFF);
        assert_eq!(lerp_argb(0xFF000000, 0xFF00FF00, 0.5), 0xFF008000);

        let (h0, a0, rem0, _) = banner_envelope(0, 4500);
        assert!(h0 <= 0.05 && a0 <= 0.05 && rem0 >= 0.99);

        let (hm, am, remm, _) = banner_envelope(2250, 4500);
        assert!((hm - 1.0).abs() < 0.01 && (am - 1.0).abs() < 0.01 && (remm - 0.5).abs() < 0.02);

        let (he, ae, reme, _) = banner_envelope(4600, 4500);
        assert_eq!((he, ae, reme), (0.0, 0.0, 0.0));
    }

    #[test]
    fn exits_freedom_game_hud_within_4s_after_game_closes() {
        let mut tracker = HudSceneTracker::new();
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "freedom".into();
        let snap = LiveSnapshot::default();

        let game_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "valorant".into(),
            gpu_util_pct: 65.0,
            gpu_watts: 90.0,
            is_fullscreen_app: true,
            user_active: true,
            apps: vec![AppLiveMetric {
                app_key: "valorant".into(),
                name: "VALORANT".into(),
                exe_name: "VALORANT-Win64-Shipping.exe".into(),
                watts: 95.0,
                gpu_pct: 65.0,
                is_foreground: true,
                category: Some("game".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let desktop_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "chrome".into(),
            gpu_util_pct: 3.0,
            gpu_watts: 10.0,
            apps: vec![AppLiveMetric {
                app_key: "chrome".into(),
                name: "Google Chrome".into(),
                exe_name: "chrome.exe".into(),
                watts: 6.0,
                is_foreground: true,
                category: Some("browser".into()),
                ..Default::default()
            }],
            ..Default::default()
        };

        let _ = tracker.observe_tick(&game_tick(1_000), &snap, &settings, None);
        let in_game = tracker.observe_tick(&game_tick(4_500), &snap, &settings, None);
        assert_eq!(in_game.scene, HudSceneKind::Game);

        // After closing game completely, HUD returns to Standard within 3.5s
        let exited = tracker.observe_tick(&desktop_tick(8_000), &snap, &settings, None);
        assert_eq!(exited.scene, HudSceneKind::Standard);
    }
}
