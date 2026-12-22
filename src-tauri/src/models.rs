use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MiniPlayerBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub movie_dirs: Vec<String>,
    pub series_dirs: Vec<String>,
    pub anime_dirs: Vec<String>,
    pub thumbnail_cache_dir: String,
    pub tmdb_api_key: String,
    pub auto_play_next: bool,
    pub open_in_external_player: bool,
    pub external_player_path: String,
    pub mini_player_shortcut: String,
    pub mini_player_size: String,
    pub mini_player_bounds: Option<MiniPlayerBounds>,
    pub volume: f64,
    pub is_muted: bool,
    pub last_non_zero_volume: f64,
    pub phone_mode_enabled: bool,
    pub phone_mode_port: u16,
    pub phone_mode_custom_ip: String,
    pub phone_mode_pin: String,
    pub discord_rpc_enabled: bool,
    pub discord_client_id: String,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        let app_data = std::env::var("APPDATA")
            .unwrap_or_else(|_| "C:\\Users\\Default\\AppData\\Roaming".to_string());
        let thumb_dir = std::path::PathBuf::from(&app_data)
            .join("NetFlixxy")
            .join("thumbnails")
            .to_string_lossy()
            .to_string();

        Self {
            movie_dirs: vec![
                "D:\\Movies & Series\\Movies".to_string(),
                "D:\\Movies & Series\\English Movies".to_string(),
                "D:\\Movies & Series\\Hindi Movies".to_string(),
            ],
            series_dirs: vec!["D:\\Movies & Series\\Series".to_string()],
            anime_dirs: vec!["D:\\Movies & Series\\Anime".to_string()],
            thumbnail_cache_dir: thumb_dir,
            tmdb_api_key: String::new(),
            auto_play_next: true,
            open_in_external_player: false,
            external_player_path: "vlc".to_string(),
            mini_player_shortcut: "CommandOrControl+M".to_string(),
            mini_player_size: "M".to_string(),
            mini_player_bounds: None,
            volume: 1.0,
            is_muted: false,
            last_non_zero_volume: 0.5,
            phone_mode_enabled: false,
            phone_mode_port: 8080,
            phone_mode_custom_ip: String::new(),
            phone_mode_pin: "1234".to_string(),
            discord_rpc_enabled: true,
            discord_client_id: "868487355114323968".to_string(),
            extra: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitle {
    pub path: String,
    pub label: String,
    pub ext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MovieItem {
    pub id: String,
    #[serde(rename = "type")]
    pub item_type: String,
    pub title: String,
    pub year: Option<i32>,
    pub resolution: Option<String>,
    pub file_path: String,
    pub folder_path: String,
    pub poster: Option<String>,
    pub poster_source: Option<String>,
    pub metadata_source: Option<String>,
    pub backdrop: Option<String>,
    #[serde(default)]
    pub overview: String,
    #[serde(default)]
    pub subtitles: Vec<ExternalSubtitle>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub mtime: f64,
    #[serde(default)]
    pub added_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeItem {
    pub id: String,
    pub season: i32,
    pub episode: i32,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_title: Option<String>,
    pub raw_name: String,
    pub file_path: String,
    pub resolution: Option<String>,
    #[serde(default)]
    pub subtitles: Vec<ExternalSubtitle>,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub mtime: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SeriesItem {
    pub id: String,
    #[serde(rename = "type")]
    pub item_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub title: String,
    pub year: Option<i32>,
    pub folder_path: String,
    pub poster: Option<String>,
    pub poster_source: Option<String>,
    pub metadata_source: Option<String>,
    pub backdrop: Option<String>,
    #[serde(default)]
    pub overview: String,
    #[serde(default)]
    pub seasons: HashMap<String, Vec<EpisodeItem>>,
    #[serde(default)]
    pub added_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ParsedScanFile {
    pub file_path: String,
    pub title: String,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub category: String,
    pub resolution: Option<String>,
    pub poster: Option<String>,
    pub poster_source: String,
    pub metadata_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SkippedScanFile {
    pub file_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    #[serde(default)]
    pub parsed_files: Vec<ParsedScanFile>,
    #[serde(default)]
    pub skipped_files: Vec<SkippedScanFile>,
    #[serde(default)]
    pub total_videos: usize,
    #[serde(default)]
    pub total_skipped: usize,
    pub generated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryData {
    #[serde(default)]
    pub movies: Vec<MovieItem>,
    #[serde(default)]
    pub series: Vec<SeriesItem>,
    #[serde(default)]
    pub anime: Vec<SeriesItem>,
    #[serde(default)]
    pub scan_report: ScanReport,
    #[serde(default)]
    pub total_files: usize,
    pub scanned_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEntry {
    pub file_path: String,
    #[serde(default)]
    pub current_time: f64,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub percentage: i64,
    #[serde(default)]
    pub completed: bool,
    #[serde(default)]
    pub sub_delay: f64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProgressSaveInput {
    pub current_time: Option<f64>,
    pub duration: Option<f64>,
    pub completed: Option<bool>,
    pub sub_delay: Option<f64>,
    pub immediate_flush: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WatchedShow {
    pub id: String,
    #[serde(rename = "type")]
    pub show_type: Option<String>,
    pub title: String,
    pub year: Option<i32>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub banner: Option<String>,
    #[serde(default)]
    pub overview: String,
    #[serde(default)]
    pub genres: Vec<String>,
    pub total_seasons: Option<i32>,
    pub total_episodes: Option<i32>,
    pub rating: Option<Value>,
    pub completed_at: Option<i64>,
    pub position: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleState {
    #[serde(default)]
    pub media_prefs: HashMap<String, Value>,
    #[serde(default)]
    pub custom_files: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackInfo {
    pub index: i32,
    pub audio_index: usize,
    pub codec: String,
    pub channels: i32,
    pub layout: String,
    pub language: String,
    pub title: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackInfo {
    pub id: String,
    #[serde(rename = "type")]
    pub track_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sub_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub label: String,
    pub is_forced: bool,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDetails {
    pub v_codec: String,
    pub a_codec: String,
    pub duration: f64,
    pub ext: String,
    pub is_direct_playable: bool,
    pub audio_tracks: Vec<AudioTrackInfo>,
    pub subtitle_tracks: Vec<SubtitleTrackInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneModeStatus {
    pub enabled: bool,
    pub ip: String,
    pub adapter_name: String,
    pub gateway: Option<String>,
    pub is_custom: bool,
    pub port: u16,
    pub url: String,
    pub custom_ip: String,
    pub pin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgressEvent {
    pub phase: String,
    pub current_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
}
