//! Curated whitelist-based Windows application recognition for per-app WASAPI Process Loopback.
//!
//! Only processes matching `KNOWN_AUDIO_APPS` are returned so system utilities and background
//! helpers never clutter the user's audio source picker. Multi-process apps (e.g. Chrome,
//! NetEase Cloud Music, Spotify) are collapsed to their root parent PID so Windows
//! `INCLUDE_TARGET_PROCESS_TREE` captures audio from all child renderer processes.

use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    path::{Path, PathBuf},
};

use image::{DynamicImage, ImageFormat};
use relay_core::audio::{AudioAppCategory, AudioProcessEntry};
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System, UpdateKind};
use windows_icons::{IconSize, get_icon_by_path_with_size, get_icon_by_process_id_with_size};

/// Whitelisted Windows executable entry recognized as a user-facing audio source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KnownAudioApp {
    pub exe_lower: &'static str,
    pub display_name: &'static str,
    pub category: AudioAppCategory,
}

/// Self-maintained whitelist of supported music, browser, video, voice, and creative apps.
/// Ordering within each category determines display priority.
pub const KNOWN_AUDIO_APPS: &[KnownAudioApp] = &[
    // 音乐播放器（优先展示，方便推流音乐到麦克风）
    KnownAudioApp {
        exe_lower: "cloudmusic.exe",
        display_name: "网易云音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "qqmusic.exe",
        display_name: "QQ 音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "spotify.exe",
        display_name: "Spotify",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "kugou.exe",
        display_name: "酷狗音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "kuwo.exe",
        display_name: "酷我音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "soda.exe",
        display_name: "汽水音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "qishui.exe",
        display_name: "汽水音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "applemusic.exe",
        display_name: "Apple Music",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "lx-music-desktop.exe",
        display_name: "洛雪音乐",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "yesplaymusic.exe",
        display_name: "YesPlayMusic",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "foobar2000.exe",
        display_name: "foobar2000",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "aimp.exe",
        display_name: "AIMP",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "musicbee.exe",
        display_name: "MusicBee",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "tidal.exe",
        display_name: "TIDAL",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "microsoft.media.player.exe",
        display_name: "Windows 媒体播放器",
        category: AudioAppCategory::Music,
    },
    KnownAudioApp {
        exe_lower: "music.ui.exe",
        display_name: "Groove 音乐",
        category: AudioAppCategory::Music,
    },
    // 浏览器
    KnownAudioApp {
        exe_lower: "chrome.exe",
        display_name: "Google Chrome",
        category: AudioAppCategory::Browser,
    },
    KnownAudioApp {
        exe_lower: "msedge.exe",
        display_name: "Microsoft Edge",
        category: AudioAppCategory::Browser,
    },
    KnownAudioApp {
        exe_lower: "firefox.exe",
        display_name: "Firefox",
        category: AudioAppCategory::Browser,
    },
    KnownAudioApp {
        exe_lower: "brave.exe",
        display_name: "Brave",
        category: AudioAppCategory::Browser,
    },
    KnownAudioApp {
        exe_lower: "arc.exe",
        display_name: "Arc",
        category: AudioAppCategory::Browser,
    },
    KnownAudioApp {
        exe_lower: "opera.exe",
        display_name: "Opera",
        category: AudioAppCategory::Browser,
    },
    // 影音播放器
    KnownAudioApp {
        exe_lower: "bilibili.exe",
        display_name: "哔哩哔哩",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "potplayermini64.exe",
        display_name: "PotPlayer",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "potplayermini.exe",
        display_name: "PotPlayer",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "vlc.exe",
        display_name: "VLC 播放器",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "mpv.exe",
        display_name: "mpv",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "douyin.exe",
        display_name: "抖音",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "qyclient.exe",
        display_name: "爱奇艺",
        category: AudioAppCategory::Video,
    },
    KnownAudioApp {
        exe_lower: "qqlive.exe",
        display_name: "腾讯视频",
        category: AudioAppCategory::Video,
    },
    // 语音与会议
    KnownAudioApp {
        exe_lower: "discord.exe",
        display_name: "Discord",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "kook.exe",
        display_name: "KOOK",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "yy.exe",
        display_name: "YY 语音",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "wemeetapp.exe",
        display_name: "腾讯会议",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "zoom.exe",
        display_name: "Zoom",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "ms-teams.exe",
        display_name: "Microsoft Teams",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "wechat.exe",
        display_name: "微信",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "weixin.exe",
        display_name: "微信",
        category: AudioAppCategory::Communication,
    },
    KnownAudioApp {
        exe_lower: "qq.exe",
        display_name: "QQ",
        category: AudioAppCategory::Communication,
    },
    // 创作与混音
    KnownAudioApp {
        exe_lower: "obs64.exe",
        display_name: "OBS Studio",
        category: AudioAppCategory::Creative,
    },
    KnownAudioApp {
        exe_lower: "fl64.exe",
        display_name: "FL Studio",
        category: AudioAppCategory::Creative,
    },
    KnownAudioApp {
        exe_lower: "adobe audition.exe",
        display_name: "Adobe Audition",
        category: AudioAppCategory::Creative,
    },
];

/// Looks up a process executable name in the curated whitelist (case-insensitive).
pub fn lookup_known_app(exe_name: &str) -> Option<(usize, KnownAudioApp)> {
    let lower = exe_name.trim().to_ascii_lowercase();
    KNOWN_AUDIO_APPS
        .iter()
        .enumerate()
        .find(|(_, app)| app.exe_lower == lower)
        .map(|(idx, app)| (idx, *app))
}

struct MatchedProcess {
    pid: u32,
    parent_pid: Option<u32>,
    exe_name: String,
    exe_path: Option<PathBuf>,
}

/// Scans running Windows processes and returns ONLY applications matching `KNOWN_AUDIO_APPS`.
/// Always excludes the current AirRelay process itself.
pub fn list_capturable_applications() -> Vec<AudioProcessEntry> {
    let refresh = ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet);
    let mut sys = System::new_with_specifics(RefreshKind::nothing().with_processes(refresh));
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, refresh);

    let self_pid = std::process::id();

    let mut groups: HashMap<usize, Vec<MatchedProcess>> = HashMap::new();
    for (&pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 == 0 || pid_u32 == self_pid {
            continue;
        }
        let exe_name = proc_info.name().to_string_lossy().trim().to_string();
        let Some((catalog_idx, _)) = lookup_known_app(&exe_name) else {
            continue;
        };
        groups.entry(catalog_idx).or_default().push(MatchedProcess {
            pid: pid_u32,
            parent_pid: proc_info.parent().map(Pid::as_u32),
            exe_name,
            exe_path: proc_info.exe().map(Path::to_path_buf),
        });
    }

    let mut ranked: Vec<(usize, AudioProcessEntry)> = Vec::with_capacity(groups.len());
    for (catalog_idx, members) in groups {
        let known = KNOWN_AUDIO_APPS[catalog_idx];
        let member_pids: HashSet<u32> = members.iter().map(|m| m.pid).collect();
        let root = members
            .iter()
            .filter(|m| m.parent_pid.is_none_or(|p| !member_pids.contains(&p)))
            .min_by_key(|m| m.pid)
            .or_else(|| members.iter().min_by_key(|m| m.pid));

        let Some(root) = root else {
            continue;
        };
        let icon_png = extract_native_icon_png(root.pid, root.exe_path.as_deref());
        ranked.push((
            catalog_idx,
            AudioProcessEntry {
                pid: root.pid,
                app_name: known.display_name.to_string(),
                exe_name: root.exe_name.clone(),
                category: known.category,
                icon_png,
            },
        ));
    }

    ranked.sort_by_key(|(idx, _)| *idx);
    ranked.into_iter().map(|(_, entry)| entry).collect()
}

fn extract_native_icon_png(pid: u32, exe_path: Option<&Path>) -> Option<Vec<u8>> {
    let rgba = exe_path
        .and_then(|path| get_icon_by_path_with_size(path, IconSize::Large).ok())
        .or_else(|| get_icon_by_process_id_with_size(pid, IconSize::Large).ok())?;
    let mut png_bytes = Vec::with_capacity(2048);
    DynamicImage::ImageRgba8(rgba)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .ok()?;
    Some(png_bytes)
}

#[cfg(test)]
mod tests {
    use relay_core::audio::AudioAppCategory;

    use super::{list_capturable_applications, lookup_known_app};

    #[test]
    fn whitelist_recognizes_known_media_apps_and_rejects_unknown_processes() {
        let (_, netease) = lookup_known_app("CloudMusic.exe").unwrap();
        assert_eq!(netease.display_name, "网易云音乐");
        assert_eq!(netease.category, AudioAppCategory::Music);

        let (_, chrome) = lookup_known_app("chrome.exe").unwrap();
        assert_eq!(chrome.category, AudioAppCategory::Browser);

        assert!(lookup_known_app("svchost.exe").is_none());
        assert!(lookup_known_app("random-updater.exe").is_none());
        assert!(lookup_known_app("airrelay-desktop.exe").is_none());
    }

    #[test]
    fn scanned_processes_only_contain_whitelisted_apps_and_exclude_self() {
        let self_pid = std::process::id();
        let apps = list_capturable_applications();
        for app in apps {
            assert_ne!(app.pid, self_pid);
            assert!(lookup_known_app(&app.exe_name).is_some());
        }
    }
}
