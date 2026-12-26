use super::HudSceneKind;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudMascot {
    #[default]
    Balanced,
    Freedom,
    Eco,
    Ultra,
    Game,
    Render,
    Edit,
    Video,
}

impl HudMascot {
    pub fn for_scene(scene: HudSceneKind, mode: &str, app_name: &str) -> Self {
        match scene {
            HudSceneKind::Standard => match mode {
                "freedom" => Self::Freedom,
                "eco" => Self::Eco,
                "ultra" => Self::Ultra,
                _ => Self::Balanced,
            },
            HudSceneKind::Game => Self::Game,
            HudSceneKind::Render if is_video_editor(app_name) => Self::Edit,
            HudSceneKind::Render => Self::Render,
            HudSceneKind::Video => Self::Video,
        }
    }

    pub fn row(self) -> usize {
        self as usize
    }

    #[cfg(target_os = "windows")]
    pub fn glyph(self) -> [u16; 9] {
        // Nine scanlines, most significant bit on the left. Shared with ActivityIcon.
        static GLYPHS: OnceLock<[[u16; 9]; 8]> = OnceLock::new();
        GLYPHS.get_or_init(|| {
            serde_json::from_str(include_str!("../../../src/assets/activity-glyphs.json"))
                .expect("eight 9x9 activity glyphs")
        })[self.row()]
    }

    #[cfg(target_os = "windows")]
    pub fn accent(self, light: bool) -> u32 {
        // Contrast pairs match ActivityArt.css, independent of budget/thermal colors.
        let (bright, ink) = match self {
            Self::Balanced => (0xFF69B9FF, 0xFF135DA6),
            Self::Freedom => (0xFFFFD173, 0xFF975000),
            Self::Eco => (0xFF66DB99, 0xFF0D754B),
            Self::Ultra => (0xFFA1AFFC, 0xFF4C50A8),
            Self::Game => (0xFFFF9175, 0xFFAE361C),
            Self::Render => (0xFFBF99FF, 0xFF6C3EC1),
            Self::Edit => (0xFFFF94C0, 0xFFA22766),
            Self::Video => (0xFF55DBE2, 0xFF00717A),
        };
        if light { ink } else { bright }
    }

    pub fn frame_ms(self) -> u64 {
        match self {
            Self::Balanced => 200,
            Self::Freedom | Self::Game => 125,
            Self::Eco | Self::Video => 250,
            Self::Ultra => 400,
            Self::Render => 160,
            Self::Edit => 150,
        }
    }
}

pub(super) fn is_video_editor(app_name: &str) -> bool {
    static ALIASES: OnceLock<Vec<String>> = OnceLock::new();
    let aliases = ALIASES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/assets/hud-editors.json"))
            .expect("valid HUD editor aliases")
    });
    let name = app_name.trim().to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name).replace(
        |c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-'),
        "",
    );
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit());
    aliases.iter().any(|alias| alias == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use HudSceneKind::*;

    #[test]
    fn scene_precedes_mode_and_selects_atlas_row_and_cadence() {
        for (scene, mode, app, row, ms) in [
            (Standard, "balanced", "", 0, 200),
            (Standard, "freedom", "", 1, 125),
            (Standard, "eco", "Resolve", 2, 250),
            (Standard, "ultra", "", 3, 400),
            (Game, "eco", "Premiere", 4, 125),
            (Render, "ultra", "Blender", 5, 160),
            (Render, "freedom", "Resolve", 6, 150),
            (Video, "balanced", "CapCut", 7, 250),
        ] {
            let mascot = HudMascot::for_scene(scene, mode, app);
            assert_eq!((mascot.row(), mascot.frame_ms()), (row, ms));
        }
        assert_eq!(HudMascot::default(), HudMascot::Balanced);
        assert_eq!(
            HudMascot::for_scene(Standard, "unknown", ""),
            HudMascot::Balanced
        );
    }

    #[test]
    fn distinguishes_editors_from_other_creative_apps() {
        for app in [
            "DaVinci Resolve Studio 19",
            "davinci-resolve",
            " Adobe Premiere Pro.exe ",
            "AfterFX.EXE",
            "Adobe After Effects 2025",
            "after-effects",
            "CapCut",
            "剪映专业版",
            "Wondershare Filmora",
            "VEGAS210.exe",
            "Shotcut",
            "Kdenlive",
            "Trình chỉnh sửa video",
        ] {
            assert_eq!(
                HudMascot::for_scene(Render, "balanced", app),
                HudMascot::Edit,
                "{app}"
            );
        }
        for app in [
            "",
            "Unresolved",
            "Adobe Media Encoder",
            "FFmpeg",
            "Unity Editor",
            "OBS",
        ] {
            assert_eq!(
                HudMascot::for_scene(Render, "balanced", app),
                HudMascot::Render,
                "{app}"
            );
        }
    }
}
