use crate::models::{AudioTrackInfo, MediaDetails, SubtitleTrackInfo};
use crate::scanner::is_subtitle_match;
use once_cell::sync::Lazy;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

static MEDIA_DETAILS_CACHE: Lazy<Mutex<HashMap<String, MediaDetails>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static RESOURCE_DIR: Lazy<Mutex<Option<PathBuf>>> = Lazy::new(|| Mutex::new(None));

pub fn set_resource_dir(dir: PathBuf) {
    if let Ok(mut g) = RESOURCE_DIR.lock() {
        *g = Some(dir);
    }
}

fn find_tool(exe_name: &str) -> PathBuf {
    if let Ok(g) = RESOURCE_DIR.lock() {
        if let Some(dir) = g.as_ref() {
            let c1 = dir.join("bin").join(exe_name);
            if c1.exists() {
                return c1;
            }
            let c2 = dir.join("_up_").join("resources").join("bin").join(exe_name);
            if c2.exists() {
                return c2;
            }
            let c3 = dir.join(exe_name);
            if c3.exists() {
                return c3;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            for candidate in [
                parent.join("bin").join(exe_name),
                parent.join("resources").join("bin").join(exe_name),
                parent.join(exe_name),
            ] {
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for candidate in [
            cwd.join("resources").join("bin").join(exe_name),
            cwd.join("..").join("resources").join("bin").join(exe_name),
        ] {
            if candidate.exists() {
                return candidate;
            }
        }
    }
    PathBuf::from(exe_name.trim_end_matches(".exe"))
}

pub fn get_ffmpeg_path() -> PathBuf {
    find_tool("ffmpeg.exe")
}

pub fn get_ffprobe_path() -> PathBuf {
    find_tool("ffprobe.exe")
}

pub fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.stdin(Stdio::null());
    cmd
}

pub fn low_priority_hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    cmd.stdin(Stdio::null());
    cmd
}

fn map_lang(code: &str) -> Option<&'static str> {
    match code {
        "hin" => Some("Hindi"),
        "eng" | "ice" => Some("English"),
        "isl" => Some("Icelandic"),
        "spa" => Some("Spanish"),
        "jpn" => Some("Japanese"),
        "fra" | "fre" => Some("French"),
        "ger" | "deu" => Some("German"),
        "kor" => Some("Korean"),
        "chi" | "zho" => Some("Chinese"),
        "tam" => Some("Tamil"),
        "tel" => Some("Telugu"),
        "mal" => Some("Malayalam"),
        "kan" => Some("Kannada"),
        "ben" => Some("Bengali"),
        "mar" => Some("Marathi"),
        "pan" => Some("Punjabi"),
        "guj" => Some("Gujarati"),
        "rus" => Some("Russian"),
        "ita" => Some("Italian"),
        "por" => Some("Portuguese"),
        "ara" => Some("Arabic"),
        "tur" => Some("Turkish"),
        _ => None,
    }
}

fn format_audio_label(stream: &Value, audio_idx: usize) -> String {
    let lang_code = stream
        .pointer("/tags/language")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let raw_title = stream
        .pointer("/tags/title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    let lang = map_lang(&lang_code)
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            if !lang_code.is_empty() && lang_code != "und" {
                lang_code.to_uppercase()
            } else {
                format!("Audio Track {}", audio_idx + 1)
            }
        });

    let channels = stream.get("channels").and_then(|v| v.as_i64()).unwrap_or(2);
    let ch_desc = match channels {
        6 => "5.1",
        8 => "7.1",
        2 => "Stereo",
        1 => "Mono",
        _ => "",
    };

    let mut parts = vec![lang.clone()];
    if !raw_title.is_empty()
        && raw_title.to_lowercase() != lang.to_lowercase()
        && !raw_title.to_lowercase().contains("visit")
    {
        parts.push(format!("({})", raw_title));
    }
    if !ch_desc.is_empty() {
        parts.push(format!("[{}]", ch_desc));
    }
    parts.join(" ")
}

fn format_subtitle_label(stream: &Value, sub_idx: usize) -> String {
    let lang_code = stream
        .pointer("/tags/language")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let raw_title = stream
        .pointer("/tags/title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    let lang = map_lang(&lang_code)
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            if !lang_code.is_empty() && lang_code != "und" {
                lang_code.to_uppercase()
            } else {
                format!("Subtitle Track {}", sub_idx + 1)
            }
        });

    let mut parts = vec![lang];
    if !raw_title.is_empty() && !raw_title.to_lowercase().contains("visit") {
        parts.push(format!("[{}]", raw_title));
    }
    parts.join(" ")
}

pub async fn get_media_details(file_path: &str) -> MediaDetails {
    if let Ok(cache) = MEDIA_DETAILS_CACHE.lock() {
        if let Some(d) = cache.get(file_path) {
            return d.clone();
        }
    }

    let fp = file_path.to_string();
    let details = tokio::task::spawn_blocking(move || probe_media_details_sync(&fp))
        .await
        .unwrap_or_else(|_| fallback_details(file_path));

    if let Ok(mut cache) = MEDIA_DETAILS_CACHE.lock() {
        cache.insert(file_path.to_string(), details.clone());
    }
    details
}

fn fallback_details(file_path: &str) -> MediaDetails {
    let ext = Path::new(file_path)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();
    MediaDetails {
        v_codec: "h264".to_string(),
        a_codec: "aac".to_string(),
        duration: 0.0,
        ext,
        is_direct_playable: false,
        audio_tracks: Vec::new(),
        subtitle_tracks: Vec::new(),
    }
}

fn probe_media_details_sync(file_path: &str) -> MediaDetails {
    let mut v_codec = "h264".to_string();
    let mut a_codec = "aac".to_string();
    let mut duration = 0.0_f64;
    let mut audio_tracks: Vec<AudioTrackInfo> = Vec::new();
    let mut subtitle_tracks: Vec<SubtitleTrackInfo> = Vec::new();

    let output = hidden_command(&get_ffprobe_path())
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=index,codec_type,codec_name,channels,channel_layout:stream_disposition=forced,default:stream_tags=language,title",
            "-of",
            "json",
            file_path,
        ])
        .output();

    if let Ok(out) = output {
        if out.status.success() {
            if let Ok(data) = serde_json::from_slice::<Value>(&out.stdout) {
                if let Some(dur_str) = data.pointer("/format/duration").and_then(|v| v.as_str()) {
                    duration = dur_str.parse::<f64>().unwrap_or(0.0);
                } else if let Some(dur_num) = data.pointer("/format/duration").and_then(|v| v.as_f64()) {
                    duration = dur_num;
                }

                let streams = data
                    .get("streams")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();

                if let Some(vs) = streams
                    .iter()
                    .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("video"))
                {
                    v_codec = vs
                        .get("codec_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("h264")
                        .to_lowercase();
                }

                let mut a_idx = 0usize;
                let mut s_idx = 0usize;
                for s in &streams {
                    let ctype = s.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
                    let s_index = s.get("index").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    let codec = s
                        .get("codec_name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_lowercase();
                    let lang = s
                        .pointer("/tags/language")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let title = s
                        .pointer("/tags/title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();

                    if ctype == "audio" {
                        let label = format_audio_label(s, a_idx);
                        let channels = s.get("channels").and_then(|v| v.as_i64()).unwrap_or(2) as i32;
                        let layout = s
                            .get("channel_layout")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if a_idx == 0 {
                            a_codec = if codec.is_empty() {
                                "aac".to_string()
                            } else {
                                codec.clone()
                            };
                        }
                        audio_tracks.push(AudioTrackInfo {
                            index: s_index,
                            audio_index: a_idx,
                            codec,
                            channels,
                            layout,
                            language: lang,
                            title,
                            label,
                        });
                        a_idx += 1;
                    } else if ctype == "subtitle" {
                        let label = format_subtitle_label(s, s_idx);
                        let forced_disp = s
                            .pointer("/disposition/forced")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0)
                            == 1;
                        let is_forced = forced_disp
                            || title.to_lowercase().contains("forced")
                            || label.to_lowercase().contains("forced");
                        subtitle_tracks.push(SubtitleTrackInfo {
                            id: format!("embed_{}", s_index),
                            track_type: "embedded".to_string(),
                            stream_index: Some(s_index),
                            sub_index: Some(s_idx),
                            codec: Some(codec),
                            language: Some(lang),
                            title: Some(title),
                            path: None,
                            label,
                            is_forced,
                            url: format!(
                                "/sub?file={}&streamIndex={}",
                                urlencoding::encode(file_path),
                                s_index
                            ),
                        });
                        s_idx += 1;
                    }
                }
            }
        }
    }

    // Check matching external subtitles in same directory
    let video_p = Path::new(file_path);
    if let Some(dir) = video_p.parent() {
        let video_base = video_p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let file_name = entry.file_name().to_string_lossy().to_string();
                if is_subtitle_match(file_path, &file_name) {
                    let full_path = entry.path().to_string_lossy().to_string();
                    let f_ext = Path::new(&file_name)
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| format!(".{}", s.to_lowercase()))
                        .unwrap_or_default();
                    let f_base = Path::new(&file_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    let trimmed = if f_base.len() >= video_base.len() {
                        f_base[video_base.len()..]
                            .trim_start_matches(['.', '_', '-'])
                            .trim()
                    } else {
                        ""
                    };
                    let label = if trimmed.is_empty() { "Default" } else { trimmed };
                    let is_forced = file_name.to_lowercase().contains("forced")
                        || label.to_lowercase().contains("forced");

                    subtitle_tracks.push(SubtitleTrackInfo {
                        id: format!("ext_{}", full_path),
                        track_type: "external".to_string(),
                        stream_index: None,
                        sub_index: None,
                        codec: None,
                        language: None,
                        title: None,
                        path: Some(full_path.clone()),
                        label: format!(
                            "External - {} ({})",
                            label,
                            f_ext.trim_start_matches('.').to_uppercase()
                        ),
                        is_forced,
                        url: format!(
                            "/sub?file={}&video={}",
                            urlencoding::encode(&full_path),
                            urlencoding::encode(file_path)
                        ),
                    });
                }
            }
        }
    }

    let ext = Path::new(file_path)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();

    let native_containers = [".mp4", ".webm", ".m4v", ".mov"];
    let native_video = ["h264", "avc", "avc1", "vp8", "vp9", "av1", "av01"];
    let native_audio = [
        "aac", "mp3", "opus", "vorbis", "flac", "wav", "pcm_s16le", "pcm_s24le", "",
    ];

    let is_direct_playable = (native_containers.contains(&ext.as_str())
        || (ext == ".mkv" && ["av1", "av01", "vp9", "vp8"].contains(&v_codec.as_str())))
        && native_video.contains(&v_codec.as_str())
        && native_audio.contains(&a_codec.as_str());

    MediaDetails {
        v_codec,
        a_codec,
        duration,
        ext,
        is_direct_playable,
        audio_tracks,
        subtitle_tracks,
    }
}
