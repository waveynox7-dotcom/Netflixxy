use crate::models::MediaDetails;
use serde_json::{json, Value};

const PIN_HTML: &str = include_str!("../assets/phone/pin.html");
const LIBRARY_HTML: &str = include_str!("../assets/phone/library.html");
const PLAYER_HTML_TEMPLATE: &str = include_str!("../assets/phone/player.html");

pub fn render_pin_html() -> &'static str {
    PIN_HTML
}

pub fn render_library_html() -> &'static str {
    LIBRARY_HTML
}

pub fn render_player_html(
    media_item: &Value,
    initial_progress: f64,
    details: &MediaDetails,
    next_episode: Option<&Value>,
) -> String {
    let ext = details.ext.as_str();
    let is_ext_direct = matches!(ext, ".mp4" | ".webm" | ".m4v" | ".mov");
    let channels = details
        .audio_tracks
        .first()
        .map(|t| t.channels)
        .unwrap_or(2);
    let is_audio_stereo = channels <= 2;
    let is_direct_playable = is_ext_direct && is_audio_stereo && details.is_direct_playable;

    let duration = media_item
        .get("duration")
        .and_then(|v| v.as_f64())
        .filter(|&d| d > 0.0)
        .unwrap_or(details.duration);

    let title = media_item
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("NetFlixxy Video");

    let next_ep_val = next_episode.map(|ne| {
        json!({
            "id": ne.get("id").cloned().unwrap_or(Value::Null),
            "title": ne.get("title").cloned().unwrap_or(Value::Null),
            "season": ne.get("season").cloned().unwrap_or(Value::Null),
            "episode": ne.get("episode").cloned().unwrap_or(Value::Null),
        })
    });

    let safe_item = json!({
        "id": media_item.get("id").cloned().unwrap_or(Value::Null),
        "title": title,
        "filePath": media_item.get("filePath").cloned().unwrap_or(Value::Null),
        "duration": duration,
        "isDirectPlayable": is_direct_playable,
        "initialProgress": initial_progress,
        "audioTracks": details.audio_tracks,
        "subtitleTracks": details.subtitle_tracks,
        "nextEpisode": next_ep_val
    });

    let safe_json_str = serde_json::to_string(&safe_item)
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c");

    let next_btn = if next_episode.is_some() {
        r#"<button class="play-pause-btn" id="nextEpBtn" onclick="playNextEpisode()" title="Next Episode" style="font-size:16px;">⏭</button>"#
    } else {
        ""
    };

    let page_title = html_escape(title);
    PLAYER_HTML_TEMPLATE
        .replace("__PAGE_TITLE__", &page_title)
        .replace("__HEADER_TITLE__", &page_title)
        .replace("__NEXT_EP_BTN__", next_btn)
        .replace("__MEDIA_ITEM_JSON__", &safe_json_str)
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
