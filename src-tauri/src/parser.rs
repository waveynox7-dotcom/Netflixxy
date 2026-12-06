use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Debug, Clone)]
pub struct ParsedMedia {
    pub raw_name: String,
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub resolution: Option<String>,
    pub is_series: bool,
    pub extension: String,
    pub file_path: String,
}

static RE_DIR_SPECIALS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(?:specials?|ova|extras?|sp)\b").unwrap());
static RE_DIR_SEASON: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(?:season|s)\s*(\d{1,2})\b").unwrap());
static RE_RES: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(2160p|4k|1080p|720p|480p|360p)\b").unwrap());
static RE_YEAR: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
static RE_PREFIX_BRACKET: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\[([a-zA-Z][^\]]*)\]\s*").unwrap());
static RE_PREFIX_PAREN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\(([a-zA-Z][^)]*)\)\s*").unwrap());
static RE_CRC: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\[(][0-9a-fA-F]{8}[\])]").unwrap());
static RE_BRACKET_TAGS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)[\[(]\s*(?:2160p|4k|1080p|720p|480p|360p|bluray|bd|web-?dl|webrip|web|hdtv|hdrip|hevc|x265|x264|h264|h265|10bit|8bit|remux|dual[\s_-]*audio|multi[\s_-]*subs?|multi[\s_-]*audio|hindi|english|tam|tel|sub|dub|aac|flac|ac3|eac3|dts)[^\])]*[\])]").unwrap()
});
static RE_SXE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)[sS](\d{1,2})\s*[-_.]?\s*[eE](\d{1,4})").unwrap());
static RE_ALT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)(\d{1,2})x(\d{1,4})").unwrap());
static RE_DASH_EP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s+-\s+(\d{1,4})(?:v\d+)?(?:\s|$|\[|\()").unwrap());
static RE_EP_ONLY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:[-_.\s]|^)(?:e|ep|episode)\s*(\d{1,4})(?:v\d+)?(?:\s|$|[-_.\[(])").unwrap()
});
static RE_UNDERSCORE_EP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)[_\s](\d{1,4})(?:v\d+)?(?:\s|_|\.|$)").unwrap());
static RE_PARENS_NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\(?(\d{1,4})\)?$").unwrap());
static RE_OVA: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\b(?:ova|special|extra)\s*(\d{1,3})\b").unwrap());
static RE_ANY_BRACKET: Lazy<Regex> = Lazy::new(|| Regex::new(r"\[.*?\]").unwrap());
static RE_TRAILING_PAREN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\(\s*(?:2160p|4k|1080p|720p|480p|360p|bluray|bd|web-?dl|hevc|x265)\s*\)")
        .unwrap()
});
static RE_DIR_ANY_BRACKET: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\[[^\]]+\]\s*").unwrap());

pub fn parse_filename(file_path: &str) -> ParsedMedia {
    let normalized = file_path.replace('\\', "/");
    let segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    let full_name = segments.last().copied().unwrap_or(file_path);
    let dirnames = if segments.len() > 1 {
        &segments[..segments.len() - 1]
    } else {
        &[][..]
    };

    let (basename, ext) = match full_name.rfind('.') {
        Some(pos) if pos > 0 => (&full_name[..pos], full_name[pos + 1..].to_lowercase()),
        Some(0) => ("", full_name[1..].to_lowercase()),
        _ => (full_name, String::new()),
    };

    let raw = basename.trim();
    if raw.is_empty() {
        return ParsedMedia {
            raw_name: full_name.to_string(),
            title: String::new(),
            year: None,
            season: None,
            episode: None,
            resolution: None,
            is_series: false,
            extension: ext,
            file_path: file_path.to_string(),
        };
    }

    let mut season: Option<i32> = None;
    let mut episode: Option<i32> = None;
    let mut is_series = false;

    for d in dirnames.iter().rev() {
        if RE_DIR_SPECIALS.is_match(d) {
            season = Some(0);
            is_series = true;
            break;
        }
        if let Some(caps) = RE_DIR_SEASON.captures(d) {
            if let Some(m) = caps.get(1) {
                season = m.as_str().parse::<i32>().ok();
                is_series = true;
                break;
            }
        }
    }

    let res_match = RE_RES.find(raw);
    let resolution = RE_RES.captures(raw).and_then(|c| c.get(1)).map(|m| {
        let up = m.as_str().to_uppercase();
        if up == "4K" { "2160P".to_string() } else { up }
    });

    let year_match = RE_YEAR.find(raw);
    let year = RE_YEAR
        .captures(raw)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<i32>().ok());

    let mut working = raw.to_string();
    working = RE_PREFIX_BRACKET.replace(&working, "").to_string();
    working = RE_PREFIX_PAREN.replace(&working, "").to_string();
    working = RE_CRC.replace_all(&working, " ").to_string();
    working = RE_BRACKET_TAGS.replace_all(&working, " ").to_string();

    let mut cutoff_index: Option<usize> = None;

    if let Some(caps) = RE_SXE.captures(&working) {
        season = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        episode = caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = caps.get(0).map(|m| m.start());
        is_series = true;
    } else if let Some(caps) = RE_ALT.captures(&working) {
        season = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        episode = caps.get(2).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = caps.get(0).map(|m| m.start());
        is_series = true;
    } else if let Some(caps) = RE_DASH_EP.captures(&working) {
        episode = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = caps.get(0).map(|m| m.start());
        is_series = true;
    } else if let Some(caps) = RE_EP_ONLY.captures(&working) {
        episode = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = caps.get(0).map(|m| m.start());
        is_series = true;
    } else if let Some(caps) = RE_OVA.captures(&working) {
        season = Some(0);
        episode = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = caps.get(0).map(|m| m.start());
        is_series = true;
    } else if let Some(caps) = RE_PARENS_NUM.captures(working.trim()) {
        episode = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = Some(0);
        is_series = true;
    } else if let Some(caps) = RE_UNDERSCORE_EP.captures(&working) {
        episode = caps.get(1).and_then(|m| m.as_str().parse::<i32>().ok());
        cutoff_index = caps.get(0).map(|m| m.start());
        is_series = true;
    }

    if is_series && season.is_none() {
        season = Some(1);
    }

    if let Some(idx) = cutoff_index {
        if idx > 0 {
            working = working[..idx].to_string();
        } else {
            working.clear();
        }
    } else if let Some(ym) = year_match {
        if ym.start() > 0 && ym.start() <= working.len() {
            working = working[..ym.start()].to_string();
        }
    } else if let Some(rm) = res_match {
        if rm.start() > 0 && rm.start() <= working.len() {
            working = working[..rm.start()].to_string();
        }
    }

    working = RE_ANY_BRACKET.replace_all(&working, " ").to_string();
    working = RE_TRAILING_PAREN.replace_all(&working, " ").to_string();
    working = working
        .trim_end_matches(['-', '–', '—', '_', '.', ' '])
        .trim()
        .replace(['.', '_'], " ");
    working = working.split_whitespace().collect::<Vec<_>>().join(" ");

    let all_digits = !working.is_empty() && working.chars().all(|c| c.is_ascii_digit());
    if working.is_empty() || working.chars().count() < 2 || all_digits {
        if !dirnames.is_empty() {
            let mut candidate = dirnames[dirnames.len() - 1];
            if (RE_DIR_SEASON.is_match(candidate) || RE_DIR_SPECIALS.is_match(candidate))
                && dirnames.len() > 1
            {
                candidate = dirnames[dirnames.len() - 2];
            }
            let c1 = RE_DIR_ANY_BRACKET.replace(candidate, "").to_string();
            let c2 = RE_ANY_BRACKET.replace_all(&c1, " ").to_string();
            working = c2
                .replace(['.', '_'], " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
    }

    let title = working
        .split_whitespace()
        .map(|w| {
            if w.contains('\'') || w.contains(':') || w.contains('/') || w.contains('-') {
                w.to_string()
            } else {
                let mut chars = w.chars();
                match chars.next() {
                    Some(first) => {
                        let first_up: String = first.to_uppercase().collect();
                        let rest: String = chars.as_str().to_lowercase();
                        format!("{}{}", first_up, rest)
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    ParsedMedia {
        raw_name: raw.to_string(),
        title: if title.is_empty() {
            raw.to_string()
        } else {
            title
        },
        year,
        season,
        episode,
        resolution,
        is_series,
        extension: ext,
        file_path: file_path.to_string(),
    }
}
