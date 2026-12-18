use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NfoMetadata {
    pub title: Option<String>,
    pub original_title: Option<String>,
    pub year: Option<u16>,
    pub overview: Option<String>,
    pub genres: Vec<String>,
}

/// Parses Kodi / Jellyfin / Emby `.nfo` XML sidecar files cleanly if present alongside media.
pub fn parse_nfo_file(path: &Path) -> Option<NfoMetadata> {
    static RE_GENRE: OnceLock<Regex> = OnceLock::new();
    let text = std::fs::read_to_string(path).ok()?;
    if !text.contains('<') {
        return None;
    }

    let title = extract_tag(&text, "title");
    let original_title = extract_tag(&text, "originaltitle");
    let overview = extract_tag(&text, "plot").or_else(|| extract_tag(&text, "outline"));
    let year = extract_tag(&text, "year")
        .and_then(|y| y.parse::<u16>().ok())
        .filter(|y| (1900..=2099).contains(y));

    let genre_re = RE_GENRE.get_or_init(|| Regex::new(r"(?is)<genre>\s*(.*?)\s*</genre>").unwrap());
    let genres: Vec<String> = genre_re
        .captures_iter(&text)
        .filter_map(|c| {
            let g = c.get(1)?.as_str().trim();
            if g.is_empty() {
                None
            } else {
                Some(g.to_string())
            }
        })
        .collect();

    Some(NfoMetadata {
        title,
        original_title,
        year,
        overview,
        genres,
    })
}

fn extract_tag(xml: &str, tag: &str) -> Option<String> {
    static RE_TITLE: OnceLock<Regex> = OnceLock::new();
    static RE_ORIG_TITLE: OnceLock<Regex> = OnceLock::new();
    static RE_PLOT: OnceLock<Regex> = OnceLock::new();
    static RE_OUTLINE: OnceLock<Regex> = OnceLock::new();
    static RE_YEAR: OnceLock<Regex> = OnceLock::new();

    let re = match tag {
        "title" => RE_TITLE.get_or_init(|| Regex::new(r"(?is)<title>\s*(.*?)\s*</title>").unwrap()),
        "originaltitle" => RE_ORIG_TITLE
            .get_or_init(|| Regex::new(r"(?is)<originaltitle>\s*(.*?)\s*</originaltitle>").unwrap()),
        "plot" => RE_PLOT.get_or_init(|| Regex::new(r"(?is)<plot>\s*(.*?)\s*</plot>").unwrap()),
        "outline" => {
            RE_OUTLINE.get_or_init(|| Regex::new(r"(?is)<outline>\s*(.*?)\s*</outline>").unwrap())
        }
        "year" => RE_YEAR.get_or_init(|| Regex::new(r"(?is)<year>\s*(.*?)\s*</year>").unwrap()),
        _ => return None,
    };
    let val = re.captures(xml)?.get(1)?.as_str().trim();
    if val.is_empty() {
        None
    } else {
        Some(
            val.replace("&amp;", "&")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'"),
        )
    }
}
