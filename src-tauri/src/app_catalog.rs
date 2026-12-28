use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct CanonicalAppIdentity {
    pub app_key: String,
    pub name: String,
    pub exe_name: String,
    pub category: String, // game | browser | creative | dev | media | system
    pub is_game: bool,
    pub is_render_creative: bool,
    pub is_video_player: bool,
    pub is_browser: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeVersionInfo {
    pub product_name: Option<String>,
    pub company_name: Option<String>,
    pub file_description: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ExeInspection {
    pub is_unity_game: bool,
    pub is_unreal_game: bool,
    pub is_godot_game: bool,
    pub pe_info: PeVersionInfo,
}

static EXE_INSPECTION_CACHE: OnceLock<Mutex<HashMap<String, ExeInspection>>> = OnceLock::new();

fn is_ignored_key(s: &str) -> bool {
    matches!(
        s,
        "" | "unknown"
            | "unknown.exe"
            | "emi"
            | "emi.exe"
            | "none"
            | "n/a"
            | "idle"
            | "system idle process"
    )
}

fn is_windows_system_exe(low: &str) -> bool {
    matches!(
        low,
        "system"
            | "system interrupts"
            | "windows-system"
            | "svchost"
            | "dwm"
            | "csrss"
            | "audiodg"
            | "runtimebroker"
            | "searchhost"
            | "shellexperiencehost"
            | "startmenuexperiencehost"
            | "systemsettings"
            | "fontdrvhost"
            | "smss"
            | "wininit"
            | "services"
            | "lsass"
    )
}

fn is_non_game_helper_stem(low: &str) -> bool {
    if matches!(
        low,
        "steam"
            | "steamwebhelper"
            | "hoyoplay"
            | "hyp"
            | "hyphelper"
            | "epicgameslauncher"
            | "epicwebhelper"
            | "riotclientservices"
            | "riotclientux"
            | "battle.net"
            | "agent"
            | "eadesktop"
            | "eabackgroundservice"
            | "ubisoftconnect"
            | "upc"
            | "gog galaxy"
            | "galaxyclient"
            | "zfgamebrowser"
            | "unity"
            | "unityhub"
            | "unrealeditor"
            | "ue4editor"
            | "unrealbuildtool"
            | "unrealfrontend"
            | "unrealpak"
            | "unrealheadertool"
            | "shadercompileworker"
            | "crashreportclient"
            | "robloxstudiobeta"
            | "roblox-studio"
            | "robloxcrashhandler"
            | "webwallpaper32"
            | "webwallpaper64"
            | "wallpaper32"
            | "wallpaper64"
            | "wallpaper-engine"
            | "ui32"
            | "setup"
            | "dxsetup"
            | "beservice"
            | "gameoverlayui"
            | "gameoverlayui64"
            | "microsoft.gamingapp"
            | "microsoft.gamingservices"
            | "microsoft.xboxgamingoverlay"
    ) {
        return true;
    }

    low.starts_with("unins")
        || low.starts_with("vcredist")
        || low.starts_with("ueprereq")
        || low.starts_with("easyanticheat")
        || low.starts_with("battleye")
        || low.starts_with("unitycrashhandler")
        || low.contains("crashpad")
        || low.contains("crashhandler")
        || low.contains("crashreport")
        || low.ends_with("updater")
        || low.ends_with("installer")
        || low.ends_with("launcher")
}

pub fn is_render_creative_key(low: &str) -> bool {
    matches!(
        low,
        "adobe premiere pro"
            | "premiere"
            | "afterfx"
            | "after-effects"
            | "resolve"
            | "davinci-resolve"
            | "blender"
            | "obs64"
            | "obs32"
            | "obs"
            | "capcut"
            | "handbrake"
            | "handbrakecli"
            | "ffmpeg"
            | "photoshop"
            | "lightroom"
            | "illustrator"
            | "indesign"
            | "mediaencoder"
            | "adobe media encoder"
            | "unity"
            | "unrealeditor"
            | "ue4editor"
            | "godot"
            | "robloxstudiobeta"
            | "roblox-studio"
            | "vegas190"
            | "vegas200"
            | "vegas210"
            | "filmora"
            | "cinema 4d"
            | "maya"
            | "3dsmax"
            | "houdini"
            | "substance painter"
            | "topaz video ai"
            | "shotcut"
            | "kdenlive"
            | "figma"
            | "canva"
            | "gimp"
            | "inkscape"
            | "krita"
            | "aseprite"
            | "clipstudiopaint"
            | "audacity"
            | "fl64"
            | "ableton live"
    )
}

pub fn is_video_player_key(low: &str) -> bool {
    matches!(
        low,
        "vlc"
            | "mpv"
            | "potplayermini64"
            | "potplayermini"
            | "potplayer"
            | "mpc-hc64"
            | "mpc-hc"
            | "mpc-be64"
            | "mpc-be"
            | "microsoft.media.player"
            | "video.ui"
            | "kmplayer"
            | "kodi"
            | "plex"
            | "jellyfinmediaplayer"
            | "netflix"
    )
}

pub fn is_media_chat_key(low: &str) -> bool {
    is_video_player_key(low)
        || matches!(
            low,
            "discord"
                | "zalo"
                | "telegram"
                | "messenger"
                | "slack"
                | "teams"
                | "ms-teams"
                | "zoom"
                | "skype"
                | "whatsapp"
                | "viber"
                | "signal"
                | "line"
                | "spotify"
                | "itunes"
                | "applemusic"
                | "foobar2000"
                | "aimp"
                | "twitch"
                | "tiktok"
                | "soundcloud"
        )
}

pub fn is_browser_key(low: &str) -> bool {
    matches!(
        low,
        "chrome"
            | "msedge"
            | "firefox"
            | "opera"
            | "operagx"
            | "brave"
            | "vivaldi"
            | "arc"
            | "zen"
            | "waterfox"
            | "coccoc"
            | "tor"
            | "chromium"
            | "floorp"
            | "librewolf"
            | "thorium"
    )
}

pub fn is_dev_ai_key(low: &str) -> bool {
    matches!(
        low,
        "antigravity"
            | "vscode"
            | "code"
            | "code - insiders"
            | "cursor"
            | "windsurf"
            | "openai.codex"
            | "codex"
            | "chatgpt"
            | "claude"
            | "gemini"
            | "ollama"
            | "ollama_llama_server"
            | "lm studio"
            | "lm-studio"
            | "comfyui"
            | "python"
            | "pythonw"
            | "node"
            | "deno"
            | "bun"
            | "rustc"
            | "cargo"
            | "rustup"
            | "rustup-init"
            | "git"
            | "gh"
            | "powershell"
            | "pwsh"
            | "windowsterminal"
            | "wt"
            | "wsl"
            | "docker"
            | "docker desktop"
            | "language_server"
            | "luatools"
            | "uv"
            | "devenv"
            | "msbuild"
            | "clang"
            | "clangd"
            | "gcc"
            | "go"
            | "java"
            | "dotnet"
            | "idea64"
            | "pycharm64"
            | "webstorm64"
            | "rider64"
            | "clion64"
            | "goland64"
            | "datagrip64"
            | "studio64"
            | "sublime_text"
            | "notepad++"
            | "nvim"
            | "postman"
            | "insomnia"
            | "dbeaver"
            | "pgadmin4"
            | "notion"
            | "obsidian"
            | "winword"
            | "excel"
            | "powerpnt"
            | "onenote"
            | "acrobat"
            | "foxitpdfreader"
            | "soffice"
    ) || low.starts_with("language_server")
        || low.starts_with("codex")
}

fn known_app_lookup(low: &str) -> Option<CanonicalAppIdentity> {
    let mk = |k: &str, n: &str, e: &str, cat: &str, g: bool, r: bool, v: bool, b: bool| {
        CanonicalAppIdentity {
            app_key: k.into(),
            name: n.into(),
            exe_name: e.into(),
            category: cat.into(),
            is_game: g,
            is_render_creative: r,
            is_video_player: v,
            is_browser: b,
        }
    };

    Some(match low {
        // Games
        "b1" | "b1-win64-shipping" | "black-myth-wukong" => {
            mk("black-myth-wukong", "Black Myth: Wukong", "b1-Win64-Shipping.exe", "game", true, false, false, false)
        }
        "apk2" | "apk2-win64-shipping" | "demon-slayer-2" => {
            mk("demon-slayer-2", "Demon Slayer: Hinokami Chronicles 2", "APK2.exe", "game", true, false, false, false)
        }
        "zenlesszonezero" | "zenless-zone-zero" => {
            mk("zenless-zone-zero", "Zenless Zone Zero", "ZenlessZoneZero.exe", "game", true, false, false, false)
        }
        "starrail" | "honkai-star-rail" => {
            mk("honkai-star-rail", "Honkai: Star Rail", "StarRail.exe", "game", true, false, false, false)
        }
        "genshinimpact" | "yuanshen" | "genshin-impact" => {
            mk("genshin-impact", "Genshin Impact", "GenshinImpact.exe", "game", true, false, false, false)
        }
        "nsunsc" | "naruto-storm-connections" => {
            mk("naruto-storm-connections", "Naruto x Boruto Storm Connections", "NSUNSC.exe", "game", true, false, false, false)
        }
        "pcbs" => mk("pcbs", "PC Building Simulator", "PCBS.exe", "game", true, false, false, false),
        "pcbs2" | "pc-building-sim-2" => {
            mk("pc-building-sim-2", "PC Building Simulator 2", "PCBS2.exe", "game", true, false, false, false)
        }
        "tlou-i" => mk("tlou-i", "The Last of Us Part I", "tlou-i.exe", "game", true, false, false, false),
        "tlou-ii" => mk("tlou-ii", "The Last of Us Part II", "tlou-ii.exe", "game", true, false, false, false),
        "forzahorizon6" => mk("forza-horizon-6", "Forza Horizon 6", "ForzaHorizon6.exe", "game", true, false, false, false),
        "forzahorizon5" => mk("forza-horizon-5", "Forza Horizon 5", "ForzaHorizon5.exe", "game", true, false, false, false),
        "bloodstrike" => mk("blood-strike", "Blood Strike", "BloodStrike.exe", "game", true, false, false, false),
        "valorant-win64-shipping" | "valorant" => {
            mk("valorant", "VALORANT", "VALORANT-Win64-Shipping.exe", "game", true, false, false, false)
        }
        "league of legends" => mk("league-of-legends", "League of Legends", "League of Legends.exe", "game", true, false, false, false),
        "cs2" => mk("cs2", "Counter-Strike 2", "cs2.exe", "game", true, false, false, false),
        "cyberpunk2077" => mk("cyberpunk-2077", "Cyberpunk 2077", "Cyberpunk2077.exe", "game", true, false, false, false),
        "eldenring" => mk("elden-ring", "Elden Ring", "eldenring.exe", "game", true, false, false, false),
        "robloxplayerbeta" | "roblox" => mk("roblox", "Roblox Player", "RobloxPlayerBeta.exe", "game", true, false, false, false),
        "wuthering waves" | "client-win64-shipping" => {
            mk("wuthering-waves", "Wuthering Waves", "Client-Win64-Shipping.exe", "game", true, false, false, false)
        }

        // Creative / Render / Video Editing
        "robloxstudiobeta" | "roblox-studio" => {
            mk("roblox-studio", "Roblox Studio", "RobloxStudioBeta.exe", "creative", false, true, false, false)
        }
        "blender" => mk("blender", "Blender", "blender.exe", "creative", false, true, false, false),
        "resolve" | "davinci-resolve" => mk("davinci-resolve", "DaVinci Resolve", "Resolve.exe", "creative", false, true, false, false),
        "adobe premiere pro" | "premiere" => mk("premiere", "Adobe Premiere Pro", "Adobe Premiere Pro.exe", "creative", false, true, false, false),
        "afterfx" | "after-effects" => mk("after-effects", "Adobe After Effects", "AfterFX.exe", "creative", false, true, false, false),
        "obs64" | "obs32" | "obs" => mk("obs", "OBS Studio", "obs64.exe", "creative", false, true, false, false),
        "capcut" => mk("capcut", "CapCut", "CapCut.exe", "creative", false, true, false, false),
        "handbrake" => mk("handbrake", "HandBrake", "HandBrake.exe", "creative", false, true, false, false),
        "ffmpeg" => mk("ffmpeg", "FFmpeg", "ffmpeg.exe", "creative", false, true, false, false),
        "photoshop" => mk("photoshop", "Adobe Photoshop", "Photoshop.exe", "creative", false, true, false, false),
        "unity" => mk("unity", "Unity Editor", "Unity.exe", "creative", false, true, false, false),
        "unrealeditor" | "ue4editor" => mk("unreal-editor", "Unreal Editor", "UnrealEditor.exe", "creative", false, true, false, false),

        // Video Players & Media / Chat
        "vlc" => mk("vlc", "VLC Media Player", "vlc.exe", "media", false, false, true, false),
        "mpv" => mk("mpv", "MPV Player", "mpv.exe", "media", false, false, true, false),
        "potplayermini64" | "potplayermini" | "potplayer" => {
            mk("potplayer", "PotPlayer", "PotPlayerMini64.exe", "media", false, false, true, false)
        }
        "mpc-hc64" | "mpc-hc" => mk("mpc-hc", "MPC-HC", "mpc-hc64.exe", "media", false, false, true, false),
        "discord" => mk("discord", "Discord", "Discord.exe", "media", false, false, false, false),
        "zalo" => mk("zalo", "Zalo", "Zalo.exe", "media", false, false, false, false),
        "spotify" => mk("spotify", "Spotify", "Spotify.exe", "media", false, false, false, false),

        // Browsers
        "chrome" => mk("chrome", "Google Chrome", "chrome.exe", "browser", false, false, false, true),
        "msedge" => mk("msedge", "Microsoft Edge", "msedge.exe", "browser", false, false, false, true),
        "firefox" => mk("firefox", "Mozilla Firefox", "firefox.exe", "browser", false, false, false, true),
        "opera" | "operagx" => mk("opera", "Opera GX", "opera.exe", "browser", false, false, false, true),
        "brave" => mk("brave", "Brave Browser", "brave.exe", "browser", false, false, false, true),

        // Dev & AI
        "code" | "vscode" => mk("vscode", "Visual Studio Code", "Code.exe", "dev", false, false, false, false),
        "antigravity" => mk("antigravity", "Antigravity", "Antigravity.exe", "dev", false, false, false, false),
        "powerpnt" => mk("powerpnt", "Microsoft PowerPoint", "POWERPNT.EXE", "dev", false, false, false, false),
        "ollama" | "ollama_llama_server" => mk("ollama", "Ollama", "ollama.exe", "dev", false, false, false, false),
        "lm studio" | "lm-studio" => mk("lm-studio", "LM Studio", "LM Studio.exe", "dev", false, false, false, false),
        "comfyui" => mk("comfyui", "ComfyUI", "ComfyUI.exe", "dev", false, false, false, false),

        // System & Launchers / Utilities
        "wattpulse" | "wattpulsesensor" => mk("wattpulse", "WattPulse", "WattPulse.exe", "system", false, false, false, false),
        "msedgewebview2" => mk("webview2-runtime", "WebView2 Runtime", "msedgewebview2.exe", "system", false, false, false, false),
        "steam" | "steamwebhelper" => mk("steam", "Steam", "steam.exe", "system", false, false, false, false),
        "webwallpaper64" | "webwallpaper32" | "wallpaper64" | "wallpaper32" | "wallpaper-engine" => {
            mk("wallpaper-engine", "Wallpaper Engine", "webwallpaper64.exe", "system", false, false, false, false)
        }
        "explorer" => mk("explorer", "File Explorer", "explorer.exe", "system", false, false, false, false),
        "msmpeng" | "windows-defender" => mk("windows-defender", "Windows Security", "MsMpEng.exe", "system", false, false, false, false),
        "hyphelper" | "hyp" | "hoyoplay" => mk("hoyoplay", "HoYoPlay Launcher", "HYPHelper.exe", "system", false, false, false, false),
        _ => return None,
    })
}

/// Extracts a clean game folder title when an executable lives inside a known PC game store library
/// (Steam, Epic Games, Riot Games, XboxGames, HoYoPlay/miHoYo, Battle.net/Blizzard, Ubisoft, EA/Origin, GOG, itch.io).
pub fn extract_game_store_folder_title(raw_path: &str) -> Option<String> {
    let normalized = raw_path.replace('\\', "/");
    let lower = normalized.to_lowercase();

    let patterns: &[(&str, &[&str])] = &[
        (
            "steamapps/common/",
            &[
                "steamworks shared",
                "steamlinuxruntime",
                "proton",
                "wallpaper_engine",
                "lossless scaling",
                "blender",
                "aseprite",
            ],
        ),
        ("epic games/", &["launcher", "directxredist", "ue_"]),
        ("riot games/", &["riot client"]),
        ("xboxgames/", &[]),
        ("hoyoplay/games/", &[]),
        ("hoyoverse/", &["launcher"]),
        ("mihoyo/", &["launcher"]),
        ("ubisoft/ubisoft game launcher/games/", &[]),
        ("ea games/", &[]),
        ("origin games/", &[]),
        ("gog galaxy/games/", &[]),
        ("gog games/", &[]),
        ("battle.net/games/", &[]),
        ("blizzard/", &["battle.net"]),
        ("itch/apps/", &[]),
    ];

    for (marker, ignored_folders) in patterns {
        if let Some(idx) = lower.find(marker) {
            let after = &normalized[idx + marker.len()..];
            let folder = after.split('/').next()?.trim();
            if folder.is_empty() {
                continue;
            }
            let folder_low = folder.to_lowercase();
            if ignored_folders
                .iter()
                .any(|ign| folder_low == *ign || folder_low.starts_with(ign))
            {
                return None;
            }
            // Don't treat a direct executable file right under the store root as a game folder
            if folder_low.ends_with(".exe") {
                continue;
            }
            return Some(folder.chars().take(42).collect());
        }
    }

    None
}

/// Checks whether an executable path on disk belongs to a Unity game build
/// (`UnityPlayer.dll`, `<ExeStem>_Data/`, or `GameAssembly.dll` + `MonoBleedingEdge/`).
pub fn is_unity_game_on_disk(exe_path: &Path) -> bool {
    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let Some(stem) = exe_path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let low = stem.to_lowercase();
    if is_non_game_helper_stem(&low) {
        return false;
    }

    if parent.join("UnityPlayer.dll").is_file() {
        return true;
    }
    if parent.join(format!("{stem}_Data")).is_dir() {
        return true;
    }
    if parent.join("GameAssembly.dll").is_file() && parent.join("MonoBleedingEdge").is_dir() {
        return true;
    }
    false
}

/// Checks whether an executable path on disk belongs to a packaged or Development Unreal Engine game
/// (even when renamed without `-Win64-Shipping`).
pub fn is_unreal_game_on_disk(exe_path: &Path) -> bool {
    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let Some(stem) = exe_path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let low = stem.to_lowercase();
    if is_non_game_helper_stem(&low) || low.contains("unrealeditor") || low.contains("ue4editor") {
        return false;
    }

    // Layout 1: <Root>/<Project>/Binaries/Win64/<Game>.exe (or Win32)
    let parent_name = parent
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if parent_name == "win64" || parent_name == "win32" {
        if let Some(binaries_dir) = parent.parent() {
            let bin_name = binaries_dir
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if bin_name == "binaries" {
                if let Some(project_dir) = binaries_dir.parent() {
                    if project_dir.join("Content").join("Paks").is_dir()
                        || project_dir.join("Engine").is_dir()
                    {
                        return true;
                    }
                    if let Some(root_dir) = project_dir.parent() {
                        if root_dir.join("Engine").is_dir() {
                            return true;
                        }
                    }
                    if project_dir.join("Content").is_dir() && project_dir.join("Config").is_dir() {
                        return true;
                    }
                }
            }
        }
    }

    // Layout 2: <Root>/<BootstrapGame>.exe with sibling Engine/ and <Project>/Binaries/Win64 or Content/Paks
    if parent.join("Engine").is_dir() {
        if parent.join("Engine").join("Binaries").is_dir() {
            return true;
        }
        if let Ok(entries) = std::fs::read_dir(parent) {
            for entry in entries.flatten().take(16) {
                let p = entry.path();
                if p.is_dir()
                    && (p.join("Binaries").join("Win64").is_dir()
                        || p.join("Content").join("Paks").is_dir())
                {
                    return true;
                }
            }
        }
    }

    false
}

/// Checks whether an executable path on disk belongs to an exported Godot game (`<ExeStem>.pck`).
pub fn is_godot_game_on_disk(exe_path: &Path) -> bool {
    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let Some(stem) = exe_path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let low = stem.to_lowercase();
    if low.starts_with("godot") || is_non_game_helper_stem(&low) {
        return false;
    }
    parent.join(format!("{stem}.pck")).is_file()
}

fn clean_pe_string(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches('\0')
        .replace(['\r', '\n', '\t'], " ");
    let collapsed: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.len() < 2 {
        return None;
    }
    let low = collapsed.to_lowercase();
    if matches!(
        low.as_str(),
        "microsoft® windows® operating system"
            | "microsoft windows operating system"
            | "windows"
            | "bootstrappackagedgame"
            | "unrealengine"
            | "unreal engine"
            | "unity"
            | "unityplayer"
            | "application"
            | "unknown"
            | "n/a"
            | "none"
    ) || low.starts_with("todo:")
        || low.starts_with('<')
    {
        return None;
    }
    Some(collapsed.chars().take(48).collect())
}

#[cfg(windows)]
pub fn read_pe_version_info(exe_path: &Path) -> PeVersionInfo {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    if !exe_path.is_file() {
        return PeVersionInfo::default();
    }

    let wide_path: Vec<u16> = OsStr::new(exe_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), Some(&mut handle));
        if size == 0 || size > 1_048_576 {
            return PeVersionInfo::default();
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            0,
            size,
            buf.as_mut_ptr() as *mut c_void,
        )
        .is_err()
        {
            return PeVersionInfo::default();
        }

        let query_str = |subblock: &str| -> Option<String> {
            let sub_w: Vec<u16> = OsStr::new(subblock)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(
                buf.as_ptr() as *const c_void,
                PCWSTR(sub_w.as_ptr()),
                &mut ptr,
                &mut len,
            )
            .as_bool()
                && !ptr.is_null()
                && len > 0
            {
                let slice = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let text = String::from_utf16_lossy(&slice[..end]);
                return clean_pe_string(&text);
            }
            None
        };

        // Determine translation codepage(s) from \VarFileInfo\Translation
        let mut prefixes: Vec<String> = Vec::new();
        {
            let trans_w: Vec<u16> = OsStr::new(r"\VarFileInfo\Translation")
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(
                buf.as_ptr() as *const c_void,
                PCWSTR(trans_w.as_ptr()),
                &mut ptr,
                &mut len,
            )
            .as_bool()
                && !ptr.is_null()
                && len >= 4
            {
                let pair_count = (len as usize / 4).min(4);
                let pairs = std::slice::from_raw_parts(ptr as *const u16, pair_count * 2);
                for i in 0..pair_count {
                    let lang = pairs[i * 2];
                    let cp = pairs[i * 2 + 1];
                    prefixes.push(format!(r"\StringFileInfo\{:04x}{:04x}", lang, cp));
                }
            }
        }
        for fallback in [r"\StringFileInfo\040904b0", r"\StringFileInfo\000004b0"] {
            if !prefixes.iter().any(|p| p.eq_ignore_ascii_case(fallback)) {
                prefixes.push(fallback.into());
            }
        }

        let mut info = PeVersionInfo::default();
        for pref in &prefixes {
            if info.product_name.is_none() {
                info.product_name = query_str(&format!(r"{pref}\ProductName"));
            }
            if info.company_name.is_none() {
                info.company_name = query_str(&format!(r"{pref}\CompanyName"));
            }
            if info.file_description.is_none() {
                info.file_description = query_str(&format!(r"{pref}\FileDescription"));
            }
            if info.product_name.is_some()
                && info.company_name.is_some()
                && info.file_description.is_some()
            {
                break;
            }
        }
        info
    }
}

#[cfg(not(windows))]
pub fn read_pe_version_info(_exe_path: &Path) -> PeVersionInfo {
    PeVersionInfo::default()
}

pub fn inspect_exe_path_cached(exe_path: &str) -> ExeInspection {
    let trimmed = exe_path.trim().trim_matches('"');
    if trimmed.is_empty() || (!trimmed.contains('\\') && !trimmed.contains('/')) {
        return ExeInspection::default();
    }
    // Skip raw NT device paths (e.g. \Device\HarddiskVolume5\...) for disk fs checks
    if trimmed.to_lowercase().starts_with(r"\device\") {
        return ExeInspection::default();
    }

    let cache_key = trimmed.to_lowercase();
    let cache = EXE_INSPECTION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&cache_key) {
            return hit.clone();
        }
    }

    let path = Path::new(trimmed);
    let result = if path.is_file() {
        ExeInspection {
            is_unity_game: is_unity_game_on_disk(path),
            is_unreal_game: is_unreal_game_on_disk(path),
            is_godot_game: is_godot_game_on_disk(path),
            pe_info: read_pe_version_info(path),
        }
    } else {
        ExeInspection::default()
    };

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 2048 {
            guard.clear();
        }
        guard.insert(cache_key, result.clone());
    }
    result
}

/// Infers an app category from PE CompanyName / ProductName / FileDescription metadata
/// for software not listed in the fixed catalog.
pub fn infer_category_from_pe(pe: &PeVersionInfo, exe_stem_low: &str) -> Option<&'static str> {
    let company = pe.company_name.as_deref().unwrap_or("").to_lowercase();
    let product = pe.product_name.as_deref().unwrap_or("").to_lowercase();
    let desc = pe.file_description.as_deref().unwrap_or("").to_lowercase();
    let combined = format!("{company} {product} {desc}");
    if combined.trim().is_empty() {
        return None;
    }

    // 1. Creative / 3D / Video / Audio / Design studios
    const CREATIVE_COMPANIES: &[&str] = &[
        "adobe",
        "autodesk",
        "blackmagic design",
        "blender foundation",
        "maxon",
        "sidefx",
        "foundry",
        "corel",
        "serif",
        "affinity",
        "wondershare",
        "magix",
        "topaz labs",
        "image-line",
        "ableton",
        "steinberg",
        "cockos",
        "celsys",
        "figma",
        "canva",
        "obs project",
        "dxo",
        "capture one",
        "avid",
    ];
    if CREATIVE_COMPANIES.iter().any(|c| company.contains(c)) {
        return Some("creative");
    }
    if product.contains("photoshop")
        || product.contains("premiere")
        || product.contains("after effects")
        || product.contains("davinci resolve")
        || product.contains("illustrator")
        || product.contains("lightroom")
        || product.contains("cinema 4d")
        || product.contains("autocad")
        || product.contains("3ds max")
        || product.contains("maya")
        || product.contains("substance")
        || product.contains("clip studio")
        || product.contains("fl studio")
    {
        return Some("creative");
    }

    // 2. Developer tools & AI
    const DEV_COMPANIES: &[&str] = &[
        "jetbrains",
        "github",
        "docker",
        "postman",
        "python software",
        "node.js",
        "openai",
        "anthropic",
        "anysphere",
        "codeium",
        "sublime hq",
        "hashicorp",
        "dbeaver",
        "insomnia",
        "gitkraken",
    ];
    if DEV_COMPANIES.iter().any(|c| company.contains(c)) {
        return Some("dev");
    }
    if product.contains("visual studio")
        || product.contains("intellij")
        || product.contains("pycharm")
        || product.contains("webstorm")
        || product.contains("android studio")
        || product.contains("docker desktop")
        || product.contains("windows terminal")
    {
        return Some("dev");
    }

    // 3. Browsers
    if product.contains("browser")
        && (company.contains("mozilla")
            || company.contains("opera")
            || company.contains("brave")
            || company.contains("vivaldi")
            || company.contains("google")
            || company.contains("the browser company")
            || company.contains("tor project")
            || company.contains("coc coc"))
    {
        return Some("browser");
    }

    // 4. Media & Communication
    const MEDIA_COMPANIES: &[&str] = &[
        "discord",
        "spotify",
        "videolan",
        "telegram",
        "whatsapp",
        "viber",
        "slack",
        "zoom video",
        "plex",
        "jellyfin",
        "signal",
    ];
    if MEDIA_COMPANIES.iter().any(|c| company.contains(c)) {
        return Some("media");
    }

    // 5. Known Game Publishers & Studios (excluding launchers & crash handlers)
    if !is_non_game_helper_stem(exe_stem_low) {
        const GAME_COMPANIES: &[&str] = &[
            "mihoyo",
            "cognosphere",
            "hoyoverse",
            "kuro games",
            "game science",
            "cyberconnect2",
            "capcom",
            "bandai namco",
            "square enix",
            "fromsoftware",
            "cd projekt",
            "rockstar games",
            "bethesda",
            "zenimax",
            "2k games",
            "take-two",
            "sega",
            "konami",
            "naughty dog",
            "sony interactive",
            "playground games",
            "turn 10",
            "respawn entertainment",
            "bungie",
            "digital extremes",
            "grinding gear",
            "larian studios",
            "supergiant games",
            "team cherry",
            "pocketpair",
            "krafton",
            "activision",
            "blizzard entertainment",
            "riot games",
            "electronic arts",
            "ubisoft",
            "valve",
            "mojang",
            "netease",
            "garena",
        ];
        if GAME_COMPANIES.iter().any(|c| company.contains(c)) {
            return Some("game");
        }
    }

    None
}

pub fn is_ignored_non_app(raw: &str) -> bool {
    let cleaned = raw.trim().trim_matches('"').to_lowercase();
    if is_ignored_key(&cleaned) {
        return true;
    }
    let last = cleaned
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or("")
        .trim_end_matches(".exe")
        .trim();
    is_ignored_key(last)
}

fn slugify(s: &str, fallback: &str) -> String {
    let slug: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        fallback.to_string()
    } else {
        slug
    }
}

pub fn canonicalize_app_identity_with_inspection(
    raw_identifier: &str,
    fallback_name: Option<&str>,
    fallback_exe: Option<&str>,
    inspection: Option<&ExeInspection>,
) -> Option<CanonicalAppIdentity> {
    if is_ignored_non_app(raw_identifier) {
        return None;
    }

    let cleaned = raw_identifier.trim().trim_matches('"');
    let low_raw = cleaned.to_lowercase();
    if is_windows_system_exe(&low_raw) {
        return Some(CanonicalAppIdentity {
            app_key: "windows-system".into(),
            name: "Hệ thống Windows".into(),
            exe_name: fallback_exe.unwrap_or("System").into(),
            category: "system".into(),
            is_game: false,
            is_render_creative: false,
            is_video_player: false,
            is_browser: false,
        });
    }

    let mut last_seg = cleaned
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(cleaned);
    if let Some((head, _)) = last_seg.split_once('!') {
        last_seg = head;
    }
    if !last_seg.to_lowercase().ends_with(".exe") {
        if let Some((head, _)) = last_seg.split_once('_') {
            last_seg = head;
        }
    }

    let base = if last_seg.to_lowercase().ends_with(".exe") {
        &last_seg[..last_seg.len() - 4]
    } else {
        last_seg
    }
    .trim();

    if base.is_empty() || is_ignored_non_app(base) {
        return None;
    }
    let low = base.to_lowercase();

    if is_windows_system_exe(&low) {
        return Some(CanonicalAppIdentity {
            app_key: "windows-system".into(),
            name: "Hệ thống Windows".into(),
            exe_name: format!("{base}.exe"),
            category: "system".into(),
            is_game: false,
            is_render_creative: false,
            is_video_player: false,
            is_browser: false,
        });
    }

    // 1. Known canonical app lookup (always takes priority so Wallpaper Engine in Steam stays utility, etc.)
    if let Some(known) = known_app_lookup(&low) {
        return Some(known);
    }

    let owned_inspection;
    let insp = match inspection {
        Some(i) => i,
        None => {
            owned_inspection = inspect_exe_path_cached(cleaned);
            &owned_inspection
        }
    };

    let exe_name_resolved = fallback_exe.map(String::from).unwrap_or_else(|| {
        if last_seg.to_lowercase().ends_with(".exe") {
            last_seg.to_string()
        } else {
            format!("{base}.exe")
        }
    });

    let stripped_unreal = [
        "-win64-shipping",
        "-win32-shipping",
        "-win64-development",
        "-win32-development",
        "-win64-test",
    ]
    .iter()
    .find_map(|suffix| {
        if low.ends_with(suffix) {
            Some(base[..base.len() - suffix.len()].trim())
        } else {
            None
        }
    })
    .unwrap_or(base);

    let final_key_base = if stripped_unreal.is_empty() {
        low.clone()
    } else {
        stripped_unreal.to_lowercase()
    };

    let store_title = if !is_non_game_helper_stem(&low) {
        extract_game_store_folder_title(cleaned)
    } else {
        None
    };

    let is_path_unreal = !is_non_game_helper_stem(&low)
        && (low.ends_with("-win64-shipping")
            || low.ends_with("-win32-shipping")
            || low.ends_with("-win64-development")
            || low.ends_with("-win32-development"));

    let is_structural_game =
        insp.is_unity_game || insp.is_unreal_game || insp.is_godot_game || is_path_unreal || store_title.is_some();

    let is_creative = is_render_creative_key(&final_key_base) || is_render_creative_key(&low);
    let is_video = is_video_player_key(&final_key_base) || is_video_player_key(&low);
    let is_browser = is_browser_key(&final_key_base) || is_browser_key(&low);
    let is_media = is_media_chat_key(&final_key_base) || is_media_chat_key(&low);
    let is_dev = is_dev_ai_key(&final_key_base) || is_dev_ai_key(&low);

    let pe_cat = infer_category_from_pe(&insp.pe_info, &low);

    let category = if is_creative {
        "creative"
    } else if is_browser {
        "browser"
    } else if is_media {
        "media"
    } else if is_dev {
        "dev"
    } else if is_structural_game {
        "game"
    } else if let Some(cat) = pe_cat {
        cat
    } else {
        "system"
    };

    let pe_clean_name = insp
        .pe_info
        .product_name
        .as_deref()
        .or(insp.pe_info.file_description.as_deref())
        .filter(|s| !s.eq_ignore_ascii_case(&low) && !s.eq_ignore_ascii_case(&exe_name_resolved));

    let display_name = match fallback_name {
        Some(fb)
            if !fb.trim().is_empty()
                && !is_ignored_non_app(fb)
                && !fb.eq_ignore_ascii_case(&low) =>
        {
            fb.trim().to_string()
        }
        _ => {
            if let Some(pe_n) = pe_clean_name {
                pe_n.to_string()
            } else if let Some(ref st) = store_title {
                st.clone()
            } else {
                let mut chars = stripped_unreal.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => base.to_string(),
                }
            }
        }
    };

    let final_key = if let Some(ref st) = store_title {
        slugify(st, &final_key_base)
    } else {
        final_key_base
    };

    Some(CanonicalAppIdentity {
        app_key: final_key,
        name: display_name.chars().take(42).collect(),
        exe_name: exe_name_resolved,
        category: category.into(),
        is_game: category == "game",
        is_render_creative: category == "creative" || is_creative,
        is_video_player: is_video,
        is_browser: category == "browser" || is_browser,
    })
}

pub fn canonicalize_app_identity(
    raw_identifier: &str,
    fallback_name: Option<&str>,
    fallback_exe: Option<&str>,
) -> Option<CanonicalAppIdentity> {
    canonicalize_app_identity_with_inspection(raw_identifier, fallback_name, fallback_exe, None)
}

/// Maps a WinRT Global System Media Transport Controls (GSMTC) `SourceAppUserModelId`
/// to WattPulse's canonical `app_key` without reading any media title, artist, or URL.
pub fn canonicalize_aumid(aumid: &str) -> Option<String> {
    let trimmed = aumid.trim().trim_matches('"');
    if trimmed.is_empty() || is_ignored_non_app(trimmed) {
        return None;
    }
    let low = trimmed.to_lowercase();
    if low.contains("spotify") {
        return Some("spotify".into());
    }
    if low.contains("operagx") || low.contains("operasoftware") || low.contains("opera.exe") {
        return Some("opera".into());
    }
    if low.contains("chrome") {
        return Some("chrome".into());
    }
    if low.contains("msedge") {
        return Some("msedge".into());
    }
    if low.contains("308046b0af4a39cb") || low.contains("firefox") {
        return Some("firefox".into());
    }
    if low.contains("vlc") {
        return Some("vlc".into());
    }
    if low.contains("microsoft.zunevideo") || low.contains("microsoft.media.player") {
        return Some("microsoft.media.player".into());
    }
    canonicalize_app_identity(trimmed, None, None).map(|c| c.app_key)
}

/// Behavioral runtime detector for custom-engine games (C++, Rust, Vulkan/DX12/OpenGL)
/// or unknown heavy 3D applications that run fullscreen with sustained high GPU load.
#[derive(Debug, Default)]
pub struct RuntimeGameBehaviorDetector {
    sustained_sec: HashMap<String, f64>,
    inferred_games: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct BehaviorObservation<'a> {
    pub app_key: &'a str,
    pub base_category: &'a str,
    pub is_fullscreen: bool,
    pub app_gpu_pct: f64,
    pub total_gpu_pct: f64,
    pub gpu_watts: f64,
    pub gpu_video_decode_pct: f64,
    pub dt_sec: f64,
}

impl RuntimeGameBehaviorDetector {
    pub const SUSTAIN_THRESHOLD_SEC: f64 = 6.0;

    pub fn new() -> Self {
        Self::default()
    }

    fn is_excluded_from_behavioral_game(app_key: &str, base_category: &str) -> bool {
        if matches!(base_category, "browser" | "creative" | "media" | "dev") {
            return true;
        }
        let low = app_key.to_lowercase();
        is_windows_system_exe(&low)
            || is_non_game_helper_stem(&low)
            || matches!(
                low.as_str(),
                "wattpulse"
                    | "explorer"
                    | "windows-defender"
                    | "nvidia overlay"
                    | "nvcontainer"
                    | "nvdisplay.container"
                    | "webview2-runtime"
                    | "taskmgr"
                    | "lockapp"
            )
    }

    pub fn is_inferred_game(&self, app_key: &str) -> bool {
        self.inferred_games.contains(&app_key.to_lowercase())
    }

    /// Observes a live foreground tick and returns `true` if the app is now inferred as a game.
    pub fn observe_foreground(&mut self, obs: BehaviorObservation<'_>) -> bool {
        let key = obs.app_key.trim().to_lowercase();
        if key.is_empty() || Self::is_excluded_from_behavioral_game(&key, obs.base_category) {
            return false;
        }
        if obs.base_category == "game" || self.inferred_games.contains(&key) {
            return true;
        }

        let is_video_decode_dominant = obs.gpu_video_decode_pct >= 15.0 && obs.app_gpu_pct < 25.0;
        let high_gpu = obs.app_gpu_pct >= 25.0 || (obs.total_gpu_pct >= 40.0 && obs.gpu_watts >= 45.0);
        let qualifies = obs.is_fullscreen && high_gpu && !is_video_decode_dominant;

        let dt = obs.dt_sec.clamp(0.1, 10.0);
        let entry = self.sustained_sec.entry(key.clone()).or_insert(0.0);
        if qualifies {
            *entry += dt;
            if *entry >= Self::SUSTAIN_THRESHOLD_SEC {
                self.inferred_games.insert(key);
                return true;
            }
        } else {
            *entry = (*entry - dt * 0.5).max(0.0);
        }
        false
    }
}

pub fn is_app_protected(app_key: &str, protected_list: &[String]) -> bool {
    let low = app_key.to_lowercase();
    if matches!(
        low.as_str(),
        "windows-system" | "windows-defender" | "wattpulse" | "explorer" | "nvidia"
    ) {
        return true;
    }
    protected_list.iter().any(|p| p.eq_ignore_ascii_case(&low))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "wattpulse-cat-{}-{}",
            tag,
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(1)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn filters_srum_junk_and_maps_games_and_creative_apps() {
        assert!(canonicalize_app_identity("Unknown", None, None).is_none());
        assert!(canonicalize_app_identity("EMI", None, None).is_none());
        let wukong = canonicalize_app_identity(
            r"D:\SteamLibrary\steamapps\common\BlackMythWukong\b1\Binaries\Win64\b1-Win64-Shipping.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(wukong.app_key, "black-myth-wukong");
        assert_eq!(wukong.category, "game");
        assert!(wukong.is_game);

        let blender = canonicalize_app_identity("blender.exe", None, None).unwrap();
        assert_eq!(blender.category, "creative");
        assert!(blender.is_render_creative);

        let vlc = canonicalize_app_identity("vlc.exe", None, None).unwrap();
        assert_eq!(vlc.category, "media");
        assert!(vlc.is_video_player);
    }

    #[test]
    fn detects_games_across_major_store_folders_while_keeping_launchers_out() {
        let epic = canonicalize_app_identity(
            r"C:\Program Files\Epic Games\AlanWake2\AlanWake2.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(epic.category, "game");
        assert_eq!(epic.name, "AlanWake2");

        let xbox = canonicalize_app_identity(
            r"D:\XboxGames\Persona 3 Reload\Content\P3R.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(xbox.category, "game");
        assert_eq!(xbox.name, "Persona 3 Reload");

        let riot = canonicalize_app_identity(
            r"C:\Riot Games\2XKO\Live\2XKO.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(riot.category, "game");

        let ubisoft = canonicalize_app_identity(
            r"D:\Ubisoft\Ubisoft Game Launcher\games\Assassin's Creed Shadows\ACShadows.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(ubisoft.category, "game");

        let hoyo = canonicalize_app_identity(
            r"D:\HoYoPlay\games\MyNewHoyoGame\Game.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(hoyo.category, "game");

        // Launchers & Wallpaper Engine inside store folders must NOT become games
        let riot_client = canonicalize_app_identity(
            r"C:\Riot Games\Riot Client\RiotClientServices.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(riot_client.category, "system");

        let wp = canonicalize_app_identity(
            r"D:\SteamLibrary\steamapps\common\wallpaper_engine\bin\webwallpaper64.exe",
            None,
            None,
        )
        .unwrap();
        assert_eq!(wp.category, "system");
    }

    #[test]
    fn detects_self_built_unity_games_via_unityplayer_dll_or_data_dir() {
        let tmp = make_temp_dir("unity");
        let build1 = tmp.join("SpaceShooter");
        fs::create_dir_all(&build1).unwrap();
        let exe1 = build1.join("SpaceShooter.exe");
        fs::write(&exe1, b"stub").unwrap();
        fs::write(build1.join("UnityPlayer.dll"), b"stub").unwrap();

        assert!(is_unity_game_on_disk(&exe1));
        let id1 = canonicalize_app_identity(exe1.to_str().unwrap(), None, None).unwrap();
        assert_eq!(id1.category, "game");
        assert!(id1.is_game);

        // Second Unity game detected via <Exe>_Data folder alone
        let build2 = tmp.join("IndieRpg");
        fs::create_dir_all(build2.join("MyGame_Data")).unwrap();
        let exe2 = build2.join("MyGame.exe");
        fs::write(&exe2, b"stub").unwrap();
        assert!(is_unity_game_on_disk(&exe2));
        let id2 = canonicalize_app_identity(exe2.to_str().unwrap(), None, None).unwrap();
        assert_eq!(id2.category, "game");

        // Crash handler next to UnityPlayer.dll must NOT be flagged as a game
        let crash = build1.join("UnityCrashHandler64.exe");
        fs::write(&crash, b"stub").unwrap();
        assert!(!is_unity_game_on_disk(&crash));

        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn detects_unreal_games_even_when_renamed_or_development_build() {
        let tmp = make_temp_dir("unreal");
        let root = tmp.join("MyUnrealDemo");
        let bin64 = root.join("DemoProj").join("Binaries").join("Win64");
        fs::create_dir_all(&bin64).unwrap();
        fs::create_dir_all(root.join("Engine")).unwrap();

        // Renamed executable without -Win64-Shipping suffix
        let renamed_exe = bin64.join("PlayDemo.exe");
        fs::write(&renamed_exe, b"stub").unwrap();
        assert!(is_unreal_game_on_disk(&renamed_exe));
        let id = canonicalize_app_identity(renamed_exe.to_str().unwrap(), None, None).unwrap();
        assert_eq!(id.category, "game");
        assert!(id.is_game);

        // Root bootstrapper executable next to Engine/ + <Proj>/Content/Paks
        fs::create_dir_all(root.join("DemoProj").join("Content").join("Paks")).unwrap();
        let boot_exe = root.join("LaunchDemo.exe");
        fs::write(&boot_exe, b"stub").unwrap();
        assert!(is_unreal_game_on_disk(&boot_exe));

        // UnrealEditor.exe inside Engine/Binaries/Win64 must stay creative, never game
        let editor_dir = root.join("Engine").join("Binaries").join("Win64");
        fs::create_dir_all(&editor_dir).unwrap();
        let editor_exe = editor_dir.join("UnrealEditor.exe");
        fs::write(&editor_exe, b"stub").unwrap();
        assert!(!is_unreal_game_on_disk(&editor_exe));

        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn infers_category_and_clean_name_from_pe_metadata() {
        let jetbrains = ExeInspection {
            pe_info: PeVersionInfo {
                product_name: Some("RustRover".into()),
                company_name: Some("JetBrains s.r.o.".into()),
                file_description: Some("RustRover IDE".into()),
            },
            ..Default::default()
        };
        let id_jb = canonicalize_app_identity_with_inspection(
            r"C:\Program Files\JetBrains\RustRover\bin\rustrover64.exe",
            None,
            None,
            Some(&jetbrains),
        )
        .unwrap();
        assert_eq!(id_jb.category, "dev");
        assert_eq!(id_jb.name, "RustRover");

        let adobe = ExeInspection {
            pe_info: PeVersionInfo {
                product_name: Some("Adobe Audition".into()),
                company_name: Some("Adobe Inc.".into()),
                file_description: None,
            },
            ..Default::default()
        };
        let id_ad = canonicalize_app_identity_with_inspection(
            r"C:\Program Files\Adobe\Adobe Audition\Adobe Audition.exe",
            None,
            None,
            Some(&adobe),
        )
        .unwrap();
        assert_eq!(id_ad.category, "creative");
        assert_eq!(id_ad.name, "Adobe Audition");

        let autodesk = ExeInspection {
            pe_info: PeVersionInfo {
                product_name: Some("AutoCAD 2026".into()),
                company_name: Some("Autodesk, Inc.".into()),
                file_description: None,
            },
            ..Default::default()
        };
        let id_cad = canonicalize_app_identity_with_inspection(
            r"C:\Program Files\Autodesk\AutoCAD\acad.exe",
            None,
            None,
            Some(&autodesk),
        )
        .unwrap();
        assert_eq!(id_cad.category, "creative");
        assert_eq!(id_cad.name, "AutoCAD 2026");
    }

    #[cfg(windows)]
    #[test]
    fn reads_real_windows_pe_version_metadata_from_system_executable() {
        let explorer = Path::new(r"C:\Windows\explorer.exe");
        if explorer.is_file() {
            let pe = read_pe_version_info(explorer);
            assert!(
                pe.company_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains("microsoft"),
                "expected Microsoft company metadata on explorer.exe, got {:?}",
                pe
            );
        }
    }

    #[test]
    fn runtime_behavior_detector_promotes_fullscreen_high_gpu_custom_engine_but_ignores_browsers_and_video() {
        let mut det = RuntimeGameBehaviorDetector::new();

        // Custom Rust/Vulkan engine app running fullscreen at 68% GPU -> promotes after >= 6s
        for step in 0..4 {
            let res = det.observe_foreground(BehaviorObservation {
                app_key: "my-vulkan-engine",
                base_category: "system",
                is_fullscreen: true,
                app_gpu_pct: 68.0,
                total_gpu_pct: 72.0,
                gpu_watts: 110.0,
                gpu_video_decode_pct: 0.0,
                dt_sec: 1.5,
            });
            if step < 3 {
                assert!(!res, "should wait for sustained threshold before step 3");
            } else {
                assert!(res, "should infer game after 6.0s sustained fullscreen GPU load");
            }
        }
        assert!(det.is_inferred_game("my-vulkan-engine"));

        // Fullscreen browser decoding video must NEVER be misclassified as game
        for _ in 0..6 {
            let res = det.observe_foreground(BehaviorObservation {
                app_key: "chrome",
                base_category: "browser",
                is_fullscreen: true,
                app_gpu_pct: 40.0,
                total_gpu_pct: 45.0,
                gpu_watts: 55.0,
                gpu_video_decode_pct: 35.0,
                dt_sec: 1.5,
            });
            assert!(!res);
        }

        // Creative app (Blender) fullscreen high GPU must stay creative, never game
        for _ in 0..6 {
            let res = det.observe_foreground(BehaviorObservation {
                app_key: "blender",
                base_category: "creative",
                is_fullscreen: true,
                app_gpu_pct: 90.0,
                total_gpu_pct: 92.0,
                gpu_watts: 150.0,
                gpu_video_decode_pct: 0.0,
                dt_sec: 1.5,
            });
            assert!(!res);
        }

        // Unknown app decoding video fullscreen (high video decode, low 3D GPU) must NOT become game
        for _ in 0..6 {
            let res = det.observe_foreground(BehaviorObservation {
                app_key: "custom-video-player",
                base_category: "system",
                is_fullscreen: true,
                app_gpu_pct: 12.0,
                total_gpu_pct: 45.0,
                gpu_watts: 50.0,
                gpu_video_decode_pct: 32.0,
                dt_sec: 1.5,
            });
            assert!(!res);
        }
    }

    #[test]
    fn maps_plan_v2_media_presentation_and_ai_catalog_entries() {
        let spotify = canonicalize_app_identity(r"C:\Users\Admin\AppData\Roaming\Spotify\Spotify.exe", None, None).unwrap();
        assert_eq!(spotify.app_key, "spotify");
        assert_eq!(spotify.name, "Spotify");
        assert_eq!(spotify.category, "media");
        assert!(!spotify.is_game);

        let ppt = canonicalize_app_identity(r"C:\Program Files\Microsoft Office\root\Office16\POWERPNT.EXE", None, None).unwrap();
        assert_eq!(ppt.app_key, "powerpnt");
        assert_eq!(ppt.name, "Microsoft PowerPoint");
        assert_eq!(ppt.category, "dev");
        assert!(!ppt.is_game);

        let ollama1 = canonicalize_app_identity("ollama.exe", None, None).unwrap();
        let ollama2 = canonicalize_app_identity("ollama_llama_server.exe", None, None).unwrap();
        assert_eq!(ollama1.app_key, "ollama");
        assert_eq!(ollama2.app_key, "ollama");
        assert_eq!(ollama1.category, "dev");

        let lms1 = canonicalize_app_identity("LM Studio.exe", None, None).unwrap();
        let lms2 = canonicalize_app_identity("lm-studio", None, None).unwrap();
        assert_eq!(lms1.app_key, "lm-studio");
        assert_eq!(lms2.app_key, "lm-studio");
        assert_eq!(lms1.name, "LM Studio");

        let comfy = canonicalize_app_identity("ComfyUI.exe", None, None).unwrap();
        assert_eq!(comfy.app_key, "comfyui");
        assert_eq!(comfy.name, "ComfyUI");
        assert_eq!(comfy.category, "dev");
    }

    #[test]
    fn canonicalizes_winrt_gsmtc_aumids_across_desktop_and_packaged_apps() {
        assert_eq!(canonicalize_aumid("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify").as_deref(), Some("spotify"));
        assert_eq!(canonicalize_aumid("Spotify.exe").as_deref(), Some("spotify"));
        assert_eq!(canonicalize_aumid("OperaSoftware.OperaGXStable.12345").as_deref(), Some("opera"));
        assert_eq!(canonicalize_aumid(r"C:\Users\Admin\AppData\Local\Programs\Opera GX\opera.exe").as_deref(), Some("opera"));
        assert_eq!(canonicalize_aumid("Chrome").as_deref(), Some("chrome"));
        assert_eq!(canonicalize_aumid("MSEdge").as_deref(), Some("msedge"));
        assert_eq!(canonicalize_aumid("308046B0AF4A39CB").as_deref(), Some("firefox"));
        assert_eq!(canonicalize_aumid("Mozilla.Firefox").as_deref(), Some("firefox"));
        assert_eq!(canonicalize_aumid("VideoLAN.VLC").as_deref(), Some("vlc"));
        assert_eq!(
            canonicalize_aumid("Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo").as_deref(),
            Some("microsoft.media.player")
        );
        assert_eq!(canonicalize_aumid("mpv.exe").as_deref(), Some("mpv"));
        assert!(canonicalize_aumid("").is_none());
    }
}
