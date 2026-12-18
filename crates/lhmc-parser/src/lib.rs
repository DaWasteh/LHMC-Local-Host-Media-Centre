use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Comprehensive video formats from legacy (AVI/DivX/VOB/RMVB/WMV/FLV/MPG) to modern (MKV/MP4/AV1/WebM/M2TS/Canon CRM).
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "webm", "avi", "divx", "xvid", "mov", "qt", "wmv", "asf", "flv", "f4v",
    "mpg", "mpeg", "mpe", "mpv", "vob", "ts", "m2ts", "mts", "ogm", "ogv", "3gp", "3g2", "rm",
    "rmvb", "dv", "mxf", "wtv", "dvr-ms", "crm",
];

/// Comprehensive audio formats from legacy (MP3/WMA/WAV/APE/MPC) to modern/lossless (FLAC/OPUS/ALAC/M4B/DSF).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "alac", "m4a", "m4b", "aac", "ogg", "oga", "opus", "wav", "aiff", "aif", "wma",
    "wv", "ape", "mpc", "dsf", "dff", "mka", "ac3", "dts", "aa", "aax",
];

/// Comprehensive E-Book & comic formats (primarily `.epub`, plus legacy/modern fallbacks).
pub const BOOK_EXTENSIONS: &[&str] = &[
    "epub", "pdf", "cbz", "cbr", "mobi", "azw", "azw3", "fb2", "djvu",
];

/// Standard & modern raster photo formats.
pub const PHOTO_STANDARD_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "heic", "heif", "hif", "avif", "jxl", "tif", "tiff", "bmp", "gif",
];

/// Camera RAW formats (Canon EOS R5 `.cr3`, Canon `.cr2`/`.crw`, Nikon, Sony, Fuji, Leica, DNG, etc.).
pub const PHOTO_RAW_EXTENSIONS: &[&str] = &[
    "cr3", "cr2", "crw", "nef", "nrw", "arw", "srf", "sr2", "dng", "orf", "rw2", "raf", "pef",
    "srw", "3fr", "iiq", "rwl", "raw",
];

/// Photo extensions that act as fast companion previews for a matching RAW file (deduplicated!).
pub const PHOTO_COMPANION_PREVIEW_EXTENSIONS: &[&str] = &["jpg", "jpeg", "hif", "heif", "heic"];

pub const SUBTITLE_EXTENSIONS: &[&str] = &[
    "ass", "ssa", "srt", "vtt", "sup", "sub", "idx", "smi", "sami",
];

pub const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryHint {
    Mixed,
    Movie,
    Series,
    Anime,
    Music,
    MusicVideo,
    Book,
    Audiobook,
    Photo,
    HomeVideo,
    Audio,
}

impl LibraryHint {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mixed => "mixed",
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Anime => "anime",
            Self::Music => "music",
            Self::MusicVideo => "music_video",
            Self::Book => "book",
            Self::Audiobook => "audiobook",
            Self::Photo => "photo",
            Self::HomeVideo => "home_video",
            Self::Audio => "audio",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "movie" | "movies" | "film" | "filme" => Self::Movie,
            "series" | "tv" | "shows" | "serien" => Self::Series,
            "anime" | "animes" => Self::Anime,
            "music" | "musik" => Self::Music,
            "music_video" | "musicvideo" | "musicvideos" | "musikvideos" => Self::MusicVideo,
            "book" | "books" | "ebook" | "ebooks" | "bücher" | "buecher" => Self::Book,
            "audiobook" | "audiobooks" | "hörbücher" | "hoerbuecher" => Self::Audiobook,
            "photo" | "photos" | "bilder" | "fotos" | "pictures" => Self::Photo,
            "home_video" | "homevideo" | "videos" | "video" | "kamera" => Self::HomeVideo,
            "audio" | "aufnahmen" | "recordings" | "podcasts" => Self::Audio,
            _ => Self::Mixed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Movie,
    Series,
    Anime,
    Music,
    MusicVideo,
    Book,
    Audiobook,
    Photo,
    HomeVideo,
    Audio,
}

impl MediaKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Anime => "anime",
            Self::Music => "music",
            Self::MusicVideo => "music_video",
            Self::Book => "book",
            Self::Audiobook => "audiobook",
            Self::Photo => "photo",
            Self::HomeVideo => "home_video",
            Self::Audio => "audio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAssetClass {
    Video,
    Audio,
    Book,
    PhotoRaw,
    PhotoStandard,
    Subtitle,
    Nfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedMedia {
    pub kind: MediaKind,
    pub title: String,
    pub canonical_key: String,
    pub sort_title: String,
    pub artist_or_author: Option<String>,
    pub collection_name: Option<String>,
    pub genres: Vec<String>,
    pub folder_watched_hint: bool,
    pub year: Option<u16>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_end: Option<u32>,
    pub episode_sub: Option<u32>,
    pub absolute_episode: Option<u32>,
    pub special_tag: Option<String>,
    pub episode_title: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub release_group: Option<String>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub source: Option<String>,
    pub edition: Option<String>,
    pub media_role: String,
    pub is_sample: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedSubtitle {
    pub format: String,
    pub language_code: Option<String>,
    pub title: Option<String>,
    pub is_forced: bool,
    pub is_sdh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtworkKind {
    Poster,
    Backdrop,
    Logo,
    Thumb,
}

pub fn ext_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
}

pub fn is_video_file(path: &Path) -> bool {
    ext_lower(path)
        .map(|ext| VIDEO_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

pub fn is_audio_file(path: &Path) -> bool {
    ext_lower(path)
        .map(|ext| AUDIO_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

pub fn is_book_file(path: &Path) -> bool {
    ext_lower(path)
        .map(|ext| BOOK_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

pub fn is_photo_raw_file(path: &Path) -> bool {
    ext_lower(path)
        .map(|ext| PHOTO_RAW_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

pub fn is_photo_standard_file(path: &Path) -> bool {
    ext_lower(path)
        .map(|ext| PHOTO_STANDARD_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

pub fn is_photo_companion_preview(path: &Path) -> bool {
    ext_lower(path)
        .map(|ext| PHOTO_COMPANION_PREVIEW_EXTENSIONS.contains(&ext.as_str()))
        .unwrap_or(false)
}

pub fn classify_file_asset(path: &Path) -> Option<FileAssetClass> {
    let ext = ext_lower(path)?;
    let e = ext.as_str();
    if VIDEO_EXTENSIONS.contains(&e) {
        Some(FileAssetClass::Video)
    } else if AUDIO_EXTENSIONS.contains(&e) {
        Some(FileAssetClass::Audio)
    } else if BOOK_EXTENSIONS.contains(&e) {
        Some(FileAssetClass::Book)
    } else if PHOTO_RAW_EXTENSIONS.contains(&e) {
        Some(FileAssetClass::PhotoRaw)
    } else if PHOTO_STANDARD_EXTENSIONS.contains(&e) {
        Some(FileAssetClass::PhotoStandard)
    } else if SUBTITLE_EXTENSIONS.contains(&e) {
        Some(FileAssetClass::Subtitle)
    } else if e == "nfo" {
        Some(FileAssetClass::Nfo)
    } else {
        None
    }
}

/// Returns `true` for technical photo split folders (`RAW`, `CR3`, `JPG`, `JPEG`, `HIF`)
/// so that `Shoot/RAW/IMG_001.CR3` and `Shoot/JPG/IMG_001.JPG` (or `Shoot/IMG_001.JPG`)
/// collapse cleanly into ONE album and pair RAW+JPEG without showing duplicates.
/// Curated sub-albums like `Bewertet`, `Auswahl`, `Bearbeitet` return `false` and stay browsable!
pub fn is_photo_technical_subfolder(folder_name: &str) -> bool {
    matches!(
        folder_name.trim().to_ascii_lowercase().as_str(),
        "raw" | "raws" | "cr3" | "cr2" | "dng" | "nef" | "arw" | "jpg" | "jpeg" | "jpegs" | "hif" | "heif" | "heic"
    )
}

/// Resolves the logical photo album directory for a photo file, transparently stepping out of
/// technical `RAW/` or `JPG/` subfolders into the parent shoot folder.
pub fn resolve_photo_album_dir(root_path: &Path, photo_path: &Path) -> PathBuf {
    let Some(parent) = photo_path.parent() else {
        return root_path.to_path_buf();
    };
    if parent != root_path {
        if let Some(dir_name) = parent.file_name().and_then(|n| n.to_str()) {
            if is_photo_technical_subfolder(dir_name) {
                if let Some(grandparent) = parent.parent() {
                    if grandparent.starts_with(root_path) {
                        return grandparent.to_path_buf();
                    }
                }
            }
        }
    }
    parent.to_path_buf()
}

/// Classifies local artwork sidecars like `poster.jpg`, `cover.jpg`, `fanart.png`, `clearlogo.png`.
pub fn classify_artwork(path: &Path) -> Option<ArtworkKind> {
    let ext = ext_lower(path)?;
    if !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    if matches!(
        stem.as_str(),
        "poster" | "folder" | "cover" | "front" | "album" | "season-poster"
    ) || stem.ends_with("-poster")
    {
        return Some(ArtworkKind::Poster);
    }
    if matches!(stem.as_str(), "backdrop" | "fanart" | "background" | "banner")
        || stem.ends_with("-fanart")
        || stem.ends_with("-backdrop")
    {
        return Some(ArtworkKind::Backdrop);
    }
    if matches!(stem.as_str(), "logo" | "clearlogo") || stem.ends_with("-logo") {
        return Some(ArtworkKind::Logo);
    }
    if stem == "thumb" || stem.ends_with("-thumb") {
        return Some(ArtworkKind::Thumb);
    }
    None
}

/// Matches an external subtitle file against a video stem (e.g. `Episode 01.de.forced.ass`).
pub fn parse_subtitle_for_video(video_stem: &str, sub_path: &Path) -> Option<ParsedSubtitle> {
    let format = ext_lower(sub_path)?;
    if !SUBTITLE_EXTENSIONS.contains(&format.as_str()) {
        return None;
    }
    let sub_stem = sub_path.file_stem()?.to_str()?;

    let video_lower = video_stem.to_ascii_lowercase();
    let sub_lower = sub_stem.to_ascii_lowercase();

    if sub_lower == video_lower {
        return Some(ParsedSubtitle {
            format,
            language_code: None,
            title: None,
            is_forced: false,
            is_sdh: false,
        });
    }

    if !sub_lower.starts_with(&video_lower) {
        return None;
    }
    let rest = &sub_stem[video_stem.len()..];
    let first_char = rest.chars().next()?;
    if !matches!(first_char, '.' | '_' | '-' | ' ') {
        return None;
    }

    let tokens: Vec<&str> = rest[1..]
        .split(['.', '_', '-', ' '])
        .filter(|t| !t.is_empty())
        .collect();

    let mut language_code: Option<String> = None;
    let mut is_forced = false;
    let mut is_sdh = false;
    let mut extra_labels: Vec<String> = Vec::new();

    for tok in tokens {
        let low = tok.to_ascii_lowercase();
        match low.as_str() {
            "forced" | "signs" | "sign" => is_forced = true,
            "sdh" | "hi" | "cc" => is_sdh = true,
            _ => {
                if language_code.is_none() {
                    if let Some(norm) = normalize_lang_tag(&low) {
                        language_code = Some(norm.to_string());
                        continue;
                    }
                }
                extra_labels.push(tok.to_string());
            }
        }
    }

    let title = if extra_labels.is_empty() {
        None
    } else {
        Some(extra_labels.join(" "))
    };

    Some(ParsedSubtitle {
        format,
        language_code,
        title,
        is_forced,
        is_sdh,
    })
}

fn normalize_lang_tag(tag: &str) -> Option<&'static str> {
    match tag {
        "de" | "deu" | "ger" | "german" | "deutsch" => Some("deu"),
        "en" | "eng" | "english" | "englisch" => Some("eng"),
        "ja" | "jp" | "jpn" | "japanese" | "japanisch" => Some("jpn"),
        "fr" | "fra" | "fre" | "french" => Some("fra"),
        "es" | "spa" | "spanish" => Some("spa"),
        "it" | "ita" | "italian" => Some("ita"),
        "pt" | "por" | "portuguese" => Some("por"),
        "ru" | "rus" | "russian" => Some("rus"),
        "ko" | "kor" | "korean" => Some("kor"),
        "zh" | "zho" | "chi" | "chinese" => Some("zho"),
        "nl" | "nld" | "dut" | "dutch" => Some("nld"),
        "pl" | "pol" | "polish" => Some("pol"),
        "tr" | "tur" | "turkish" => Some("tur"),
        _ => None,
    }
}

// ============================================================================
// REGEX CACHE
// ============================================================================
fn re_leading_group() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\s*\[([^\[\]]{1,40})\]\s*").unwrap())
}

fn re_crc32() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\[\(][0-9A-Fa-f]{8}[\]\)]").unwrap())
}

fn re_sxxeyy() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s._\-\(\[])S(\d{1,2})[\s._\-]*E(\d{1,4})(?:\.(\d+))?(?:[\s._\-]*-?[\s._\-]*E(\d{1,4}))?(?:$|[\s._\-\)\]])",
        )
        .unwrap()
    })
}

fn re_nxnn() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-\(\[])(\d{1,2})x(\d{1,4})(?:-(\d{1,4}))?(?:$|[\s._\-\)\]])")
            .unwrap()
    })
}

fn re_anime_dash_ep() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)^(?P<title>.+?)\s+-\s+(?P<ep>\d{1,4})(?:\.(?P<sub>\d+))?(?:v\d+)?(?:\s*-\s*(?P<ep_end>\d{1,4}))?(?:\s|$|\(|\[|-[\s])",
        )
        .unwrap()
    })
}

fn re_explicit_ep() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-])(?:(?:Episode|Ep\.?|Folge)[\s._\-]*(\d{1,4})|E(\d{2,4}))(?:\.(\d+))?(?:$|[\s._\-\)\]])")
            .unwrap()
    })
}

fn re_special_tag() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Match explicit anime/TV special codes (`OVA`, `OAD`, `NCOP`, `NCED`, `SP 01`, `Special 01`),
        // without falsely matching movie editions like `(Special Extended Edition)`!
        Regex::new(r"(?i)(?:^|[\s._\-\(\[])(?:(?P<tag>OVA|OAD|OAV|NCOP|NCED)(?:[\s._\-]*(?P<num>\d{1,3}))?|(?P<stag>SP|Special)[\s._\-]*(?P<snum>\d{1,3}))(?:$|[\s._\-\)\]])")
            .unwrap()
    })
}

fn re_leading_e_ep() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^E0*(\d{1,4})(?:\s*(?:&|\+|-|und)\s*E?0*(\d{1,4}))?(?:\s*[-–—._ ]\s*(.+))?$")
            .unwrap()
    })
}

fn re_special_code_only() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:S0*(\d{1,3})|0*(\d{1,4})S)$").unwrap())
}

fn re_bare_ep_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\d{1,4})(?:\.(\d+)|([a-zA-Z]))?(?:v\d+)?(?:\s*(?:[-–—._ ]|\()\s*(.+))?$")
            .unwrap()
    })
}

fn re_folder_episode_dir() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-])(?:S\d{1,2}E\d{1,4}|E\d{2,4})(?:$|[\s._\-])").unwrap()
    })
}

fn re_season_folder() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[\s._\-])(?:season|staffel|cour|series|teil)[\s._\-]*0*(\d{1,2})\b|^s0*(\d{1,2})\b")
            .unwrap()
    })
}

fn re_disc_folder() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:cd|disc|disk|teil|part)[\s._\-]*0*(\d{1,2})\b").unwrap())
}

fn re_track_prefix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?:(\d{1,2})[-.])?(\d{1,3})[\s._\-]+(.+)$").unwrap())
}

fn re_specials_folder() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:specials?|ovas?|oads?|extras?|bonus|season[\s._\-]*0+|s0+)$").unwrap()
    })
}

fn re_season_in_title() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:[\s._\-]+)(?:(?P<ord>2nd|3rd|4th|5th|6th|7th|8th|9th)\s+Season|(?:Season|Staffel)\s*(?P<snum>\d{1,2})|S(?P<short>0?[1-9]|[1-9]\d))\b",
        )
        .unwrap()
    })
}

fn re_resolution() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(2160p|4k|uhd|1080p|1080i|720p|576p|480p)\b").unwrap())
}

fn re_codec() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(x265|h\.?265|hevc|av1|x264|h\.?264|avc|vp9|xvid|divx|mpeg2)\b").unwrap()
    })
}

fn re_source() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(remux|blu-?ray|bdrip|bdremux|web-?dl|webrip|hdtv|dvdrip|uhd\s*blu-?ray)\b")
            .unwrap()
    })
}

fn re_edition() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(special[\s._]*extended[\s._]*edition|director'?s[\s._]*cut|extended(?:[\s._]*cut|[\s._]*edition)?|uncensored|unrated|imax|remastered|final[\s._]*cut|theatrical)\b",
        )
        .unwrap()
    })
}

fn re_year_paren() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\(\[]((?:19|20)\d{2})[\)\]]").unwrap())
}

fn re_tech_cutoff() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:^|[\s._\-\(\[])(2160p|1080p|1080i|720p|576p|480p|4k|uhd|remux|blu-?ray|bdrip|web-?dl|webrip|hdtv|dvdrip|x265|h\.?265|hevc|x264|h\.?264|av1|10bit|10-bit|hdr10\+?|hdr|dv|dovi|dolby|atmos|dts-?hd|truehd|flac|aac|ac3|eac3|ddp\d|dual[\s._\-]*audio|multi|german|dl|ld|dubbed|subbed|vostfr|repack|proper|internal)(?:$|[\s._\-\)\]])",
        )
        .unwrap()
    })
}

fn re_brackets() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[[^\]]*\]|\([^\)]*\)").unwrap())
}

fn re_trailing_scene_group() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-([A-Za-z0-9]{2,24})$").unwrap())
}

fn re_sample() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(?:^|[\s._\-])(sample|trailer)(?:$|[\s._\-])").unwrap())
}

#[derive(Debug, Default)]
struct FolderContext {
    meaningful_dirs: Vec<String>,
    show_folder: Option<String>,
    folder_year: Option<u16>,
    folder_season: Option<u32>,
    folder_disc: Option<u32>,
    folder_is_specials: bool,
    path_hint: Option<LibraryHint>,
    genres: Vec<String>,
    folder_watched_hint: bool,
}

/// Detects top-level category & German/English genre folders (including `* gesehen`).
fn classify_special_folder(raw: &str) -> (Option<LibraryHint>, Vec<String>, bool, bool) {
    let trimmed = raw.trim();
    let low = trimmed.to_lowercase();

    let (base, watched) = if let Some(stripped) = low.strip_suffix(" gesehen") {
        (stripped.trim(), true)
    } else if let Some(stripped) = low.strip_suffix("_gesehen") {
        (stripped.trim(), true)
    } else {
        (low.as_str(), false)
    };

    // Category folders (e.g. `E:\Anime, Zeichentrick, Animiert`, `E:\Anime_Collection`, `E:\Bücher`, `E:\Hörbücher`, `E:\Musik`, `E:\Musikvideos`)
    if base == "anime"
        || base == "animes"
        || base.starts_with("anime,")
        || base.starts_with("anime_")
        || base.starts_with("anime ")
    {
        return (Some(LibraryHint::Anime), vec![], watched, true);
    }
    if matches!(
        base,
        "bücher" | "buecher" | "buch" | "books" | "book" | "ebooks" | "e-books" | "epub"
    ) {
        return (Some(LibraryHint::Book), vec![], watched, true);
    }
    if matches!(
        base,
        "hörbücher" | "hoerbuecher" | "hörbuch" | "audiobooks" | "audiobook" | "hörspiele"
    ) {
        return (Some(LibraryHint::Audiobook), vec![], watched, true);
    }
    if matches!(
        base,
        "musikvideos" | "musikvideo" | "music videos" | "musicvideos" | "music_videos"
    ) {
        return (Some(LibraryHint::MusicVideo), vec![], watched, true);
    }
    if matches!(base, "musik" | "music") {
        return (Some(LibraryHint::Music), vec![], watched, true);
    }
    if matches!(
        base,
        "audio"
            | "audio extrahiert"
            | "aufnahmen"
            | "recordings"
            | "podcasts"
            | "podcast"
            | "sprachmemos"
            | "voice memos"
            | "soundeffekte"
            | "sfx"
    ) {
        return (Some(LibraryHint::Audio), vec![], watched, true);
    }
    if base == "bilder"
        || base.starts_with("bilder ")
        || matches!(base, "fotos" | "photos" | "pictures")
    {
        return (Some(LibraryHint::Photo), vec![], watched, true);
    }
    if matches!(base, "movies" | "movie" | "filme" | "film") {
        return (Some(LibraryHint::Movie), vec![], watched, true);
    }
    if matches!(base, "series" | "tv" | "tv shows" | "shows" | "serien") {
        return (Some(LibraryHint::Series), vec![], watched, true);
    }

    // Genre folders (e.g. `D:\Film-serie\Action gesehen`, `Komedie horror`, `sci-fi`, `abenteuer`, ...)
    let genres: Vec<String> = match base {
        "abenteuer" | "adventure" => vec!["Abenteuer".into()],
        "action" => vec!["Action".into()],
        "drama" => vec!["Drama".into()],
        "horror" => vec!["Horror".into()],
        "kinder" | "family" | "familie" => vec!["Kinder".into()],
        "komedie" | "komödie" | "komoedie" | "comedy" => vec!["Komödie".into()],
        "komedie horror" | "komödie horror" | "horror comedy" => {
            vec!["Komödie".into(), "Horror".into()]
        }
        "krimi" | "crime" => vec!["Krimi".into()],
        "romanze" | "romance" | "romantik" => vec!["Romanze".into()],
        "sci-fi" | "scifi" | "science fiction" | "science-fiction" => vec!["Sci-Fi".into()],
        "thriller" => vec!["Thriller".into()],
        "fantasy" => vec!["Fantasy".into()],
        "doku" | "dokumentation" | "documentary" => vec!["Dokumentation".into()],
        "western" => vec!["Western".into()],
        "krieg" | "war" => vec!["Krieg".into()],
        "animation" | "zeichentrick" => vec!["Animation".into()],
        _ => vec![],
    };

    if !genres.is_empty() {
        return (None, genres, watched, true);
    }

    (None, vec![], watched, false)
}

fn analyze_folder_context(root_path: &Path, file_path: &Path) -> FolderContext {
    let mut ctx = FolderContext::default();
    let rel = file_path.strip_prefix(root_path).unwrap_or(file_path);

    let dirs: Vec<String> = rel
        .parent()
        .map(|p| {
            p.components()
                .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    for dir in &dirs {
        let (hint, genres, watched, is_meta_dir) = classify_special_folder(dir);
        if hint.is_some() {
            ctx.path_hint = hint;
        }
        for g in genres {
            if !ctx.genres.contains(&g) {
                ctx.genres.push(g);
            }
        }
        if watched {
            ctx.folder_watched_hint = true;
        }
        if is_meta_dir {
            continue;
        }
        ctx.meaningful_dirs.push(dir.clone());
    }

    let mut trimmed_dirs = ctx.meaningful_dirs.clone();
    while trimmed_dirs.len() >= 2
        && trimmed_dirs
            .last()
            .map(|d| re_folder_episode_dir().is_match(d))
            .unwrap_or(false)
    {
        trimmed_dirs.pop();
    }

    if let Some(last) = trimmed_dirs.last() {
        if re_specials_folder().is_match(last.trim()) {
            ctx.folder_is_specials = true;
            ctx.folder_season = Some(0);
            if trimmed_dirs.len() >= 2 {
                let show_dir = &trimmed_dirs[trimmed_dirs.len() - 2];
                let (clean, year) = extract_title_and_year_from_folder(show_dir);
                ctx.show_folder = Some(clean);
                ctx.folder_year = year;
            }
        } else if let Some(caps) = re_season_folder().captures(last.trim()) {
            ctx.folder_season = caps
                .get(1)
                .or_else(|| caps.get(2))
                .and_then(|m| m.as_str().parse::<u32>().ok());
            if trimmed_dirs.len() >= 2 {
                let show_dir = &trimmed_dirs[trimmed_dirs.len() - 2];
                let (clean, year) = extract_title_and_year_from_folder(show_dir);
                ctx.show_folder = Some(clean);
                ctx.folder_year = year;
            } else {
                let (clean, year) = extract_title_and_year_from_folder(last);
                if let Some((base, _)) = strip_season_from_title(&clean) {
                    ctx.show_folder = Some(base);
                } else {
                    ctx.show_folder = Some(clean);
                }
                ctx.folder_year = year;
            }
        } else if let Some(caps) = re_disc_folder().captures(last.trim()) {
            ctx.folder_disc = caps.get(1).and_then(|m| m.as_str().parse::<u32>().ok());
            if trimmed_dirs.len() >= 2 {
                let parent_dir = &trimmed_dirs[trimmed_dirs.len() - 2];
                let (clean, year) = extract_title_and_year_from_folder(parent_dir);
                ctx.show_folder = Some(clean);
                ctx.folder_year = year;
            }
        } else {
            let (clean, year) = extract_title_and_year_from_folder(last);
            if !clean.is_empty() {
                if let Some((base, snum)) = strip_season_from_title(&clean) {
                    ctx.show_folder = Some(base);
                    if ctx.folder_season.is_none() {
                        ctx.folder_season = Some(snum);
                    }
                } else {
                    ctx.show_folder = Some(clean);
                }
                ctx.folder_year = year;
            }
        }
    }

    ctx
}

fn extract_title_and_year_from_folder(folder_name: &str) -> (String, Option<u16>) {
    let mut work = folder_name.trim().to_string();
    if let Some(m) = re_leading_group().find(&work) {
        work = work[m.end()..].to_string();
    }
    let year = re_year_paren()
        .captures(&work)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u16>().ok())
        .or_else(|| extract_bare_year(&work));
    let cleaned = clean_title_fragment(&work, false);
    (cleaned, year)
}

/// Parses ANY supported media file (Video, Audio, Book, Photo/RAW) relative to its storage root.
pub fn parse_media_path(root_path: &Path, file_path: &Path, library_hint: LibraryHint) -> ParsedMedia {
    let asset_class = classify_file_asset(file_path);
    let ctx = analyze_folder_context(root_path, file_path);

    let effective_hint = match library_hint {
        LibraryHint::Mixed => ctx.path_hint.unwrap_or(LibraryHint::Mixed),
        explicit => {
            // Even inside a Movie/Mixed root, if a subfolder explicitly says `Anime`, honor it!
            if matches!(ctx.path_hint, Some(LibraryHint::Anime)) {
                LibraryHint::Anime
            } else {
                explicit
            }
        }
    };

    match asset_class {
        Some(FileAssetClass::Book) => parse_book(file_path, &ctx),
        Some(FileAssetClass::PhotoRaw) => parse_photo(root_path, file_path, &ctx, true),
        Some(FileAssetClass::PhotoStandard) => parse_photo(root_path, file_path, &ctx, false),
        Some(FileAssetClass::Audio) => {
            if effective_hint == LibraryHint::Audiobook
                || ext_lower(file_path).as_deref() == Some("m4b")
                || ext_lower(file_path).as_deref() == Some("aa")
                || ext_lower(file_path).as_deref() == Some("aax")
            {
                parse_audiobook(file_path, &ctx)
            } else if matches!(
                effective_hint,
                LibraryHint::Audio | LibraryHint::Photo | LibraryHint::HomeVideo
            ) || (effective_hint != LibraryHint::Music
                && is_extracted_or_non_music_audio(file_path))
            {
                parse_audio_recording(root_path, file_path, &ctx)
            } else {
                parse_music(file_path, &ctx)
            }
        }
        _ => {
            if effective_hint == LibraryHint::MusicVideo {
                parse_music_video(file_path, &ctx)
            } else if matches!(effective_hint, LibraryHint::Photo | LibraryHint::HomeVideo) {
                parse_home_video(root_path, file_path, &ctx)
            } else {
                parse_video(file_path, &ctx, effective_hint)
            }
        }
    }
}

fn parse_book(file_path: &Path, ctx: &FolderContext) -> ParsedMedia {
    let raw_stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Book")
        .trim();

    // Strip leading sort markers like `!Ellis, Bret Easton - American Psycho`
    let cleaned_stem = raw_stem.trim_start_matches(['!', '_', '.']).trim();

    let (artist_or_author, title) = if let Some((left, right)) = cleaned_stem.split_once(" - ") {
        let l = collapse_spaces(left.trim());
        let r = collapse_spaces(right.trim());
        if !l.is_empty() && !r.is_empty() {
            (Some(l), r)
        } else {
            (None, collapse_spaces(cleaned_stem))
        }
    } else {
        let folder_author = ctx.meaningful_dirs.first().cloned();
        (folder_author, collapse_spaces(cleaned_stem))
    };

    let sort_title = make_sort_title(&title);
    let author_slug = artist_or_author
        .as_deref()
        .map(slugify)
        .filter(|s| !s.is_empty());
    let title_slug = slugify(&title);
    let canonical_key = match author_slug {
        Some(a) => format!("book:{a}:{title_slug}"),
        None => format!("book:{title_slug}"),
    };

    ParsedMedia {
        kind: MediaKind::Book,
        title,
        canonical_key,
        sort_title,
        artist_or_author,
        collection_name: ctx.meaningful_dirs.first().cloned(),
        genres: ctx.genres.clone(),
        folder_watched_hint: ctx.folder_watched_hint,
        year: extract_year(cleaned_stem),
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: None,
        disc_number: None,
        release_group: None,
        resolution: None,
        video_codec: None,
        source: None,
        edition: None,
        media_role: "ebook".into(),
        is_sample: false,
    }
}

fn is_home_video_technical_subfolder(folder_name: &str) -> bool {
    matches!(
        folder_name.trim().to_ascii_lowercase().as_str(),
        "video" | "videos" | "clips" | "clip" | "mp4" | "mov" | "raw" | "raws"
    )
}

fn is_audio_recording_technical_subfolder(folder_name: &str) -> bool {
    matches!(
        folder_name.trim().to_ascii_lowercase().as_str(),
        "video" | "videos" | "audio" | "audio extrahiert" | "wav" | "clips" | "clip" | "raw" | "raws"
    )
}

fn is_extracted_or_non_music_audio(file_path: &Path) -> bool {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    stem.contains("audio extrahiert")
        || stem.contains("extracted audio")
        || stem.contains("sprachmemo")
        || stem.contains("voice memo")
}

/// Parses extracted audio, camera audio tracks (`R5I_* Audio Extrahiert.wav`), voice memos,
/// and non-music recordings into the dedicated `audio` category so they never clutter `Musik`!
fn parse_audio_recording(root_path: &Path, file_path: &Path, ctx: &FolderContext) -> ParsedMedia {
    let mut album_dir = file_path.parent().unwrap_or(root_path).to_path_buf();
    if album_dir != root_path {
        if let Some(name) = album_dir.file_name().and_then(|n| n.to_str()) {
            if is_audio_recording_technical_subfolder(name) {
                if let Some(gp) = album_dir.parent() {
                    if gp.starts_with(root_path) {
                        album_dir = gp.to_path_buf();
                    }
                }
            }
        }
    }

    let rel_album = album_dir.strip_prefix(root_path).unwrap_or(&album_dir);
    let parts: Vec<String> = rel_album
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
        .filter(|d| !is_audio_recording_technical_subfolder(d))
        .collect();

    let (title, collection_name, year) = if parts.is_empty() {
        let root_name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Audio")
            .to_string();
        (root_name, None, None)
    } else {
        let album_title = parts.last().cloned().unwrap_or_else(|| "Audio".into());
        let parent_chain = if parts.len() > 1 {
            Some(parts[..parts.len() - 1].join(" / "))
        } else {
            None
        };
        let year = parts
            .iter()
            .find_map(|p| {
                if p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()) {
                    p.parse::<u16>().ok().filter(|y| (1900..=2099).contains(y))
                } else {
                    None
                }
            })
            .or_else(|| extract_year(&album_title));
        (album_title, parent_chain, year)
    };

    let rel_slug = parts.iter().map(|p| slugify(p)).collect::<Vec<_>>().join("/");
    let canonical_key = if rel_slug.is_empty() {
        format!("audio:{}", slugify(&title))
    } else {
        format!("audio:{rel_slug}")
    };

    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let seq_num = stem
        .rsplit(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())
        .and_then(|s| s.parse::<u32>().ok());

    ParsedMedia {
        kind: MediaKind::Audio,
        sort_title: make_sort_title(&title),
        title,
        canonical_key,
        artist_or_author: None,
        collection_name,
        genres: ctx.genres.clone(),
        folder_watched_hint: false,
        year,
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: seq_num,
        disc_number: None,
        release_group: None,
        resolution: None,
        video_codec: None,
        source: None,
        edition: None,
        media_role: "audio_recording".into(),
        is_sample: false,
    }
}

/// Parses camera / personal video clips (e.g. Canon R5 `.MP4`/`.MOV`/`.CRM` inside photo shoots)
/// into grouped `home_video` shoot albums so they NEVER clutter the cinema `Filme` catalog!
fn parse_home_video(root_path: &Path, file_path: &Path, ctx: &FolderContext) -> ParsedMedia {
    let mut album_dir = file_path.parent().unwrap_or(root_path).to_path_buf();
    if album_dir != root_path {
        if let Some(name) = album_dir.file_name().and_then(|n| n.to_str()) {
            if is_home_video_technical_subfolder(name) {
                if let Some(gp) = album_dir.parent() {
                    if gp.starts_with(root_path) {
                        album_dir = gp.to_path_buf();
                    }
                }
            }
        }
    }

    let rel_album = album_dir.strip_prefix(root_path).unwrap_or(&album_dir);
    let parts: Vec<String> = rel_album
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
        .filter(|d| !is_home_video_technical_subfolder(d))
        .collect();

    let (title, collection_name, year) = if parts.is_empty() {
        let root_name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Videos")
            .to_string();
        (root_name, None, None)
    } else {
        let album_title = parts.last().cloned().unwrap_or_else(|| "Videos".into());
        let parent_chain = if parts.len() > 1 {
            Some(parts[..parts.len() - 1].join(" / "))
        } else {
            None
        };
        let year = parts
            .iter()
            .find_map(|p| {
                if p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()) {
                    p.parse::<u16>().ok().filter(|y| (1900..=2099).contains(y))
                } else {
                    None
                }
            })
            .or_else(|| extract_year(&album_title));
        (album_title, parent_chain, year)
    };

    let rel_slug = parts.iter().map(|p| slugify(p)).collect::<Vec<_>>().join("/");
    let canonical_key = if rel_slug.is_empty() {
        format!("home_video:{}", slugify(&title))
    } else {
        format!("home_video:{rel_slug}")
    };

    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let seq_num = stem
        .rsplit(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())
        .and_then(|s| s.parse::<u32>().ok());

    ParsedMedia {
        kind: MediaKind::HomeVideo,
        sort_title: make_sort_title(&title),
        title,
        canonical_key,
        artist_or_author: None,
        collection_name,
        genres: ctx.genres.clone(),
        folder_watched_hint: false,
        year,
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: seq_num,
        disc_number: None,
        release_group: None,
        resolution: extract_resolution(stem),
        video_codec: extract_codec(stem),
        source: None,
        edition: None,
        media_role: "primary".into(),
        is_sample: false,
    }
}

fn parse_photo(
    root_path: &Path,
    file_path: &Path,
    ctx: &FolderContext,
    is_raw: bool,
) -> ParsedMedia {
    let album_dir = resolve_photo_album_dir(root_path, file_path);
    let rel_album = album_dir.strip_prefix(root_path).unwrap_or(&album_dir);
    let parts: Vec<String> = rel_album
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
        .filter(|d| !is_photo_technical_subfolder(d))
        .collect();

    let (title, collection_name, year) = if parts.is_empty() {
        let root_name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Fotos")
            .to_string();
        (root_name, None, None)
    } else {
        let album_title = parts.last().cloned().unwrap_or_else(|| "Fotos".into());
        let parent_chain = if parts.len() > 1 {
            Some(parts[..parts.len() - 1].join(" / "))
        } else {
            None
        };
        let year = parts
            .iter()
            .find_map(|p| {
                if p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()) {
                    p.parse::<u16>().ok().filter(|y| (1900..=2099).contains(y))
                } else {
                    None
                }
            })
            .or_else(|| extract_year(&album_title));
        (album_title, parent_chain, year)
    };

    let rel_slug = parts.iter().map(|p| slugify(p)).collect::<Vec<_>>().join("/");
    let canonical_key = if rel_slug.is_empty() {
        format!("photo:{}", slugify(&title))
    } else {
        format!("photo:{rel_slug}")
    };

    // Extract sequence number from camera filenames like `_5I_0677.CR3` or `IMG_1234.JPG`
    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let seq_num = stem
        .rsplit(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())
        .and_then(|s| s.parse::<u32>().ok());

    ParsedMedia {
        kind: MediaKind::Photo,
        sort_title: make_sort_title(&title),
        title,
        canonical_key,
        artist_or_author: None,
        collection_name,
        genres: ctx.genres.clone(),
        folder_watched_hint: false,
        year,
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: seq_num,
        disc_number: None,
        release_group: None,
        resolution: None,
        video_codec: None,
        source: None,
        edition: None,
        media_role: if is_raw {
            "raw_master".into()
        } else {
            "primary".into()
        },
        is_sample: false,
    }
}

fn parse_music(file_path: &Path, ctx: &FolderContext) -> ParsedMedia {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Track");

    let (disc_from_file, track_num, _track_title) = parse_track_and_disc(stem);
    let disc_number = ctx.folder_disc.or(disc_from_file);

    // Strip CD/Disc folder if it's the last meaningful dir
    let mut dirs = ctx.meaningful_dirs.clone();
    if dirs
        .last()
        .map(|d| re_disc_folder().is_match(d.trim()))
        .unwrap_or(false)
    {
        dirs.pop();
    }

    let (artist, album, year) = match dirs.len() {
        0 => (Some("Unknown Artist".into()), "Singles".into(), None),
        1 => (Some(dirs[0].clone()), dirs[0].clone(), extract_year(&dirs[0])),
        _ => {
            let artist = dirs[0].clone();
            let raw_album = dirs[1..].join(" - ");
            let y = extract_year(&raw_album).or_else(|| extract_bare_year(&raw_album));
            let clean_album = clean_audio_folder_title(&raw_album);
            (Some(artist), clean_album, y)
        }
    };

    let artist_slug = artist.as_deref().map(slugify).unwrap_or_else(|| "unknown".into());
    let album_slug = slugify(&album);
    let canonical_key = format!("music:{artist_slug}:{album_slug}");

    ParsedMedia {
        kind: MediaKind::Music,
        sort_title: make_sort_title(&album),
        title: album,
        canonical_key,
        artist_or_author: artist.clone(),
        collection_name: artist,
        genres: ctx.genres.clone(),
        folder_watched_hint: false,
        year,
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: track_num,
        disc_number,
        release_group: None,
        resolution: None,
        video_codec: None,
        source: None,
        edition: None,
        media_role: "audio_track".into(),
        is_sample: false,
    }
}

fn parse_audiobook(file_path: &Path, ctx: &FolderContext) -> ParsedMedia {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Audiobook");

    let (disc_from_file, track_num, _) = parse_track_and_disc(stem);
    let disc_number = ctx.folder_disc.or(disc_from_file);

    let mut dirs = ctx.meaningful_dirs.clone();
    if dirs
        .last()
        .map(|d| re_disc_folder().is_match(d.trim()))
        .unwrap_or(false)
    {
        dirs.pop();
    }

    let raw_book_name = dirs
        .first()
        .cloned()
        .unwrap_or_else(|| stem.to_string());
    let year = extract_year(&raw_book_name).or_else(|| extract_bare_year(&raw_book_name));
    let normalized = collapse_spaces(&raw_book_name.replace('_', " "));

    let (author, title) = if let Some((left, right)) = normalized.split_once(" - ") {
        (
            Some(collapse_spaces(left.trim())),
            clean_audio_folder_title(right.trim()),
        )
    } else if dirs.len() >= 2 {
        (Some(dirs[0].clone()), clean_audio_folder_title(&dirs[1]))
    } else {
        (None, clean_audio_folder_title(&normalized))
    };

    let canonical_key = match author.as_deref() {
        Some(a) => format!("audiobook:{}:{}", slugify(a), slugify(&title)),
        None => format!("audiobook:{}", slugify(&title)),
    };

    ParsedMedia {
        kind: MediaKind::Audiobook,
        sort_title: make_sort_title(&title),
        title,
        canonical_key,
        artist_or_author: author.clone(),
        collection_name: author,
        genres: ctx.genres.clone(),
        folder_watched_hint: ctx.folder_watched_hint,
        year,
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: track_num,
        disc_number,
        release_group: None,
        resolution: None,
        video_codec: None,
        source: None,
        edition: None,
        media_role: "audiobook_part".into(),
        is_sample: false,
    }
}

fn parse_music_video(file_path: &Path, ctx: &FolderContext) -> ParsedMedia {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown Music Video")
        .trim();

    let (artist, title) = if let Some((left, right)) = stem.split_once(" - ") {
        (
            Some(collapse_spaces(left.trim())),
            clean_title_fragment(right.trim(), true),
        )
    } else {
        (
            ctx.meaningful_dirs.first().cloned(),
            clean_title_fragment(stem, true),
        )
    };

    let canonical_key = match artist.as_deref() {
        Some(a) => format!("music_video:{}:{}", slugify(a), slugify(&title)),
        None => format!("music_video:{}", slugify(&title)),
    };

    ParsedMedia {
        kind: MediaKind::MusicVideo,
        sort_title: make_sort_title(&title),
        title,
        canonical_key,
        artist_or_author: artist.clone(),
        collection_name: artist,
        genres: ctx.genres.clone(),
        folder_watched_hint: ctx.folder_watched_hint,
        year: extract_year(stem),
        season: None,
        episode: None,
        episode_end: None,
        episode_sub: None,
        absolute_episode: None,
        special_tag: None,
        episode_title: None,
        track_number: None,
        disc_number: None,
        release_group: None,
        resolution: extract_resolution(stem),
        video_codec: extract_codec(stem),
        source: extract_source(stem),
        edition: None,
        media_role: "primary".into(),
        is_sample: re_sample().is_match(stem),
    }
}

fn parse_video(
    file_path: &Path,
    ctx: &FolderContext,
    effective_hint: LibraryHint,
) -> ParsedMedia {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown")
        .trim();

    let is_sample = re_sample().is_match(stem);
    let has_crc32 = re_crc32().is_match(stem);

    let mut release_group: Option<String> = None;
    let mut has_leading_fansub_group = false;
    let mut working = stem.to_string();

    if let Some(caps) = re_leading_group().captures(&working) {
        let grp = caps[1].trim().to_string();
        if !grp.is_empty() && !grp.chars().all(|c| c.is_ascii_digit()) {
            release_group = Some(grp);
            has_leading_fansub_group = true;
            working = working[caps.get(0).unwrap().end()..].trim().to_string();
        }
    }

    let resolution = extract_resolution(stem);
    let video_codec = extract_codec(stem);
    let source = extract_source(stem);
    let edition = extract_edition(stem);

    if release_group.is_none()
        && (resolution.is_some() || video_codec.is_some() || source.is_some())
    {
        let no_brackets = re_brackets().replace_all(&working, "").trim().to_string();
        if let Some(caps) = re_trailing_scene_group().captures(&no_brackets) {
            let candidate = caps[1].trim();
            let low = candidate.to_ascii_lowercase();
            if !matches!(
                low.as_str(),
                "dl" | "bit" | "264" | "265" | "hd" | "ray" | "rip" | "cut" | "sub" | "dub"
            ) {
                release_group = Some(candidate.to_string());
            }
        }
    }

    working = re_crc32().replace_all(&working, " ").trim().to_string();
    let working_norm = collapse_spaces(&working.replace('_', " "));
    let in_episodic_folder = ctx.show_folder.is_some()
        && (ctx.folder_season.is_some()
            || ctx.folder_is_specials
            || matches!(effective_hint, LibraryHint::Series | LibraryHint::Anime));

    let mut season: Option<u32> = None;
    let mut episode: Option<u32> = None;
    let mut episode_end: Option<u32> = None;
    let mut episode_sub: Option<u32> = None;
    let mut absolute_episode: Option<u32> = None;
    let mut special_tag: Option<String> = None;
    let mut episode_title: Option<String> = None;
    let mut raw_title_part: Option<String> = None;
    let mut matched_anime_style = false;

    if let Some(caps) = re_sxxeyy().captures(&working_norm) {
        let m = caps.get(0).unwrap();
        season = caps.get(1).and_then(|c| c.as_str().parse().ok());
        episode = caps.get(2).and_then(|c| c.as_str().parse().ok());
        episode_sub = caps.get(3).and_then(|c| c.as_str().parse().ok());
        episode_end = caps.get(4).and_then(|c| c.as_str().parse().ok());
        let before = working_norm[..m.start()].trim();
        let after = working_norm[m.end()..].trim();
        if !before.is_empty() {
            raw_title_part = Some(before.to_string());
        }
        episode_title = clean_episode_title(after);
    } else if let Some(caps) = re_nxnn().captures(&working_norm) {
        let m = caps.get(0).unwrap();
        season = caps.get(1).and_then(|c| c.as_str().parse().ok());
        episode = caps.get(2).and_then(|c| c.as_str().parse().ok());
        episode_end = caps.get(3).and_then(|c| c.as_str().parse().ok());
        let before = working_norm[..m.start()].trim();
        let after = working_norm[m.end()..].trim();
        if !before.is_empty() {
            raw_title_part = Some(before.to_string());
        }
        episode_title = clean_episode_title(after);
    } else if in_episodic_folder && re_leading_e_ep().is_match(&working_norm) {
        if let Some(caps) = re_leading_e_ep().captures(&working_norm) {
            episode = caps.get(1).and_then(|c| c.as_str().parse().ok());
            episode_end = caps.get(2).and_then(|c| c.as_str().parse().ok());
            season = ctx.folder_season.or(Some(1));
            episode_title = caps.get(3).and_then(|m| clean_episode_title(m.as_str()));
        }
    } else if in_episodic_folder && re_special_code_only().is_match(&working_norm) {
        if let Some(caps) = re_special_code_only().captures(&working_norm) {
            season = Some(0);
            episode = caps
                .get(1)
                .or_else(|| caps.get(2))
                .and_then(|c| c.as_str().parse().ok());
            special_tag = Some("SP".into());
        }
    } else if in_episodic_folder && re_bare_ep_prefix().is_match(&working_norm) {
        if let Some(caps) = re_bare_ep_prefix().captures(&working_norm) {
            let ep_num = caps.get(1).and_then(|c| c.as_str().parse::<u32>().ok());
            if ep_num.map(|n| n < 1900).unwrap_or(false) {
                episode = ep_num;
                episode_sub = caps.get(2).and_then(|c| c.as_str().parse().ok());
                if let Some(letter) = caps.get(3) {
                    special_tag = Some(letter.as_str().to_ascii_uppercase());
                }
                season = ctx.folder_season.or(Some(1));
                episode_title = caps.get(4).and_then(|m| clean_episode_title(m.as_str()));
            }
        }
    } else if effective_hint != LibraryHint::Movie && re_special_tag().is_match(&working_norm) {
        if let Some(caps) = re_special_tag().captures(&working_norm) {
            let m = caps.get(0).unwrap();
            let tag = caps
                .name("tag")
                .or_else(|| caps.name("stag"))
                .unwrap()
                .as_str()
                .to_ascii_uppercase();
            let num = caps
                .name("num")
                .or_else(|| caps.name("snum"))
                .and_then(|n| n.as_str().parse::<u32>().ok())
                .unwrap_or(1);
            season = Some(0);
            episode = Some(num);
            special_tag = Some(if tag == "SPECIAL" { "SP".to_string() } else { tag });
            if matches!(
                special_tag.as_deref(),
                Some("OVA" | "OAD" | "OAV" | "NCOP" | "NCED")
            ) {
                matched_anime_style = true;
            }
            let before = working_norm[..m.start()].trim();
            let after = working_norm[m.end()..].trim();
            if !before.is_empty() {
                raw_title_part = Some(before.to_string());
            }
            episode_title = clean_episode_title(after);
        }
    } else if effective_hint != LibraryHint::Movie && re_explicit_ep().is_match(&working_norm) {
        if let Some(caps) = re_explicit_ep().captures(&working_norm) {
            let m = caps.get(0).unwrap();
            episode = caps
                .get(1)
                .or_else(|| caps.get(2))
                .and_then(|c| c.as_str().parse().ok());
            episode_sub = caps.get(3).and_then(|c| c.as_str().parse().ok());
            season = ctx.folder_season.or(Some(1));
            let before = working_norm[..m.start()].trim();
            let after = working_norm[m.end()..].trim();
            if !before.is_empty() {
                raw_title_part = Some(before.to_string());
            }
            episode_title = clean_episode_title(after);
        }
    } else if effective_hint != LibraryHint::Movie && re_anime_dash_ep().is_match(&working_norm) {
        if let Some(caps) = re_anime_dash_ep().captures(&working_norm) {
            let ep_num = caps
                .name("ep")
                .and_then(|m| m.as_str().parse::<u32>().ok());
            let looks_like_year = ep_num.map(|n| (1900..=2099).contains(&n)).unwrap_or(false)
                && !has_leading_fansub_group
                && !has_crc32
                && effective_hint != LibraryHint::Anime;

            if !looks_like_year {
                let raw_t = caps.name("title").unwrap().as_str().trim().to_string();
                episode = ep_num;
                episode_sub = caps
                    .name("sub")
                    .and_then(|m| m.as_str().parse::<u32>().ok());
                episode_end = caps
                    .name("ep_end")
                    .and_then(|m| m.as_str().parse::<u32>().ok());
                absolute_episode = ep_num;
                season = ctx.folder_season.or(Some(1));
                raw_title_part = Some(raw_t);
                matched_anime_style = has_leading_fansub_group
                    || has_crc32
                    || effective_hint == LibraryHint::Anime
                    || ep_num.unwrap_or(0) >= 25;
                let after = working_norm[caps.get(0).unwrap().end()..].trim();
                episode_title = clean_episode_title(after);
            }
        }
    }

    // Unnumbered files inside explicit Season/Staffel folders (e.g. `Die Simpsons/Die Simpsons Staffel 2/Die 24 Stunden-Frist.avi`)
    // or inside a Series folder (e.g. `Sherlock/Sherlock - Die Braut des Grauens.mkv`) stay grouped under their Show!
    if episode.is_none() && ctx.show_folder.is_some() {
        if ctx.folder_season.is_some() {
            season = ctx.folder_season;
            episode = Some(0);
            let title_slug = slugify(&clean_title_fragment(&working_norm, true));
            special_tag = Some(title_slug.chars().take(24).collect());
            episode_title = Some(clean_title_fragment(&working_norm, true));
        } else if effective_hint == LibraryHint::Series {
            season = Some(0);
            episode = Some(0);
            let title_slug = slugify(&clean_title_fragment(&working_norm, true));
            special_tag = Some(title_slug.chars().take(24).collect());
            episode_title = Some(clean_title_fragment(&working_norm, true));
        }
    }

    let is_episodic = episode.is_some()
        || ctx.folder_season.is_some()
        || ctx.folder_is_specials
        || (effective_hint == LibraryHint::Series && ctx.show_folder.is_some());
    let kind = match effective_hint {
        LibraryHint::Anime => MediaKind::Anime,
        LibraryHint::Series => MediaKind::Series,
        LibraryHint::Movie => {
            if is_episodic {
                MediaKind::Series
            } else {
                MediaKind::Movie
            }
        }
        _ => {
            if matched_anime_style || (has_leading_fansub_group && (is_episodic || has_crc32)) {
                MediaKind::Anime
            } else if is_episodic {
                MediaKind::Series
            } else {
                MediaKind::Movie
            }
        }
    };

    if ctx.folder_is_specials && season.is_none() {
        season = Some(0);
    }

    // Prefer the Show folder name whenever an episodic file lives inside a dedicated Show folder,
    // so differing release tags/prefixes ALWAYS collapse into ONE single Series / Anime card!
    let candidate_title_src = if is_episodic {
        if let Some(ref folder) = ctx.show_folder {
            folder.clone()
        } else if let Some(ref raw) = raw_title_part {
            clean_title_fragment(raw, true)
        } else {
            clean_title_fragment(&working_norm, false)
        }
    } else if let Some(ref raw) = raw_title_part {
        clean_title_fragment(raw, true)
    } else {
        clean_title_fragment(&working_norm, false)
    };

    let mut final_title = candidate_title_src;
    if matches!(kind, MediaKind::Anime | MediaKind::Series) {
        if let Some((base_title, embedded_season)) = strip_season_from_title(&final_title) {
            final_title = base_title;
            if season.is_none() || season == Some(1) {
                season = Some(embedded_season);
            }
        }
    }

    if final_title.trim().is_empty() {
        final_title = ctx
            .show_folder
            .clone()
            .unwrap_or_else(|| stem.to_string());
    }

    let year = extract_year(&working)
        .or(ctx.folder_year)
        .or_else(|| {
            if kind == MediaKind::Movie {
                extract_bare_year(&working)
            } else {
                None
            }
        });

    if let Some(y) = year {
        let y_str = y.to_string();
        if final_title.ends_with(&format!(" {y_str}")) {
            let stripped = final_title[..final_title.len() - y_str.len() - 1].trim();
            if !stripped.is_empty() {
                final_title = stripped.to_string();
            }
        }
    }

    if (kind == MediaKind::Series || (kind == MediaKind::Anime && episode.is_some()))
        && season.is_none()
    {
        season = Some(1);
    }

    // Movie Franchise / Collection detection (e.g. `D:\Filme\Der Herr Der Ringe\...Die Gefährten (2001).mkv`)
    let collection_name = if kind == MediaKind::Movie {
        ctx.meaningful_dirs
            .first()
            .filter(|dir| {
                let (dir_clean, dir_year) = extract_title_and_year_from_folder(dir);
                dir_year.is_none()
                    && !dir_clean.is_empty()
                    && slugify(&dir_clean) != slugify(&final_title)
            })
            .map(|d| d.trim().to_string())
    } else {
        None
    };

    let sort_title = make_sort_title(&final_title);
    let slug = slugify(&final_title);
    let canonical_key = match (kind, year) {
        (MediaKind::Movie, Some(y)) => format!("movie:{slug}:{y}"),
        (MediaKind::Movie, None) => format!("movie:{slug}"),
        (MediaKind::Series, _) => format!("series:{slug}"),
        (MediaKind::Anime, _) => format!("anime:{slug}"),
        _ => format!("{}:{slug}", kind.as_str()),
    };

    ParsedMedia {
        kind,
        title: final_title,
        canonical_key,
        sort_title,
        artist_or_author: None,
        collection_name,
        genres: ctx.genres.clone(),
        folder_watched_hint: ctx.folder_watched_hint,
        year,
        season,
        episode,
        episode_end,
        episode_sub,
        absolute_episode,
        special_tag,
        episode_title,
        track_number: None,
        disc_number: None,
        release_group,
        resolution,
        video_codec,
        source,
        edition,
        media_role: "primary".into(),
        is_sample,
    }
}

fn parse_track_and_disc(stem: &str) -> (Option<u32>, Option<u32>, String) {
    if let Some(caps) = re_track_prefix().captures(stem.trim()) {
        let disc = caps.get(1).and_then(|m| m.as_str().parse::<u32>().ok());
        let track = caps.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
        let title = caps
            .get(3)
            .map(|m| collapse_spaces(m.as_str()))
            .unwrap_or_else(|| stem.to_string());
        if track.map(|t| t < 1900).unwrap_or(false) {
            return (disc, track, title);
        }
    }
    (None, None, stem.to_string())
}

fn clean_audio_folder_title(raw: &str) -> String {
    let s = re_brackets().replace_all(raw, " ").to_string();
    let s = s.replace('_', " ");
    let trimmed = s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—'));
    collapse_spaces(trimmed)
}

fn strip_season_from_title(title: &str) -> Option<(String, u32)> {
    let caps = re_season_in_title().captures(title)?;
    let m = caps.get(0)?;
    let num: u32 = if let Some(ord) = caps.name("ord") {
        ord.as_str().chars().next().and_then(|c| c.to_digit(10))?
    } else if let Some(snum) = caps.name("snum") {
        snum.as_str().parse().ok()?
    } else {
        let short = caps.name("short")?;
        short.as_str().parse().ok()?
    };

    let base = format!("{} {}", title[..m.start()].trim(), title[m.end()..].trim())
        .trim()
        .to_string();
    if base.is_empty() {
        None
    } else {
        Some((collapse_spaces(&base), num))
    }
}

fn extract_resolution(s: &str) -> Option<String> {
    let m = re_resolution().captures(s)?.get(1)?.as_str().to_ascii_lowercase();
    Some(match m.as_str() {
        "4k" | "uhd" => "2160p".to_string(),
        other => other.to_string(),
    })
}

fn extract_codec(s: &str) -> Option<String> {
    let m = re_codec().captures(s)?.get(1)?.as_str().to_ascii_lowercase();
    Some(match m.as_str() {
        "x265" | "h265" | "h.265" | "hevc" => "hevc".to_string(),
        "x264" | "h264" | "h.264" | "avc" => "h264".to_string(),
        other => other.to_string(),
    })
}

fn extract_source(s: &str) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for cap in re_source().captures_iter(s) {
        let m = cap.get(1)?.as_str().to_ascii_lowercase();
        let (prio, label) = if m.contains("remux") {
            (6, "remux".to_string())
        } else if m.contains("blu") || m.contains("bd") {
            (5, "bluray".to_string())
        } else if m.contains("web-dl") || m.contains("webdl") {
            (4, "web-dl".to_string())
        } else if m.contains("webrip") {
            (3, "webrip".to_string())
        } else if m.contains("hdtv") {
            (2, "hdtv".to_string())
        } else {
            (1, m)
        };
        if best.as_ref().map(|(p, _)| prio > *p).unwrap_or(true) {
            best = Some((prio, label));
        }
    }
    best.map(|(_, label)| label)
}

fn extract_edition(s: &str) -> Option<String> {
    let m = re_edition().captures(s)?.get(1)?.as_str();
    let norm = collapse_spaces(&m.replace(['.', '_'], " "));
    Some(norm)
}

fn extract_year(s: &str) -> Option<u16> {
    re_year_paren()
        .captures_iter(s)
        .filter_map(|c| c.get(1)?.as_str().parse::<u16>().ok())
        .filter(|&y| (1900..=2099).contains(&y))
        .last()
}

fn extract_bare_year(s: &str) -> Option<u16> {
    let prefix = if let Some(m) = re_tech_cutoff().find(s) {
        if m.start() > 0 {
            &s[..m.start()]
        } else {
            s
        }
    } else {
        s
    };

    let mut found: Vec<(usize, u16)> = Vec::new();
    let mut byte_idx = 0usize;
    for part in prefix.split([' ', '.', '_', '-', '(', ')', '[', ']']) {
        let start = byte_idx;
        byte_idx += part.len() + 1;
        if part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(y) = part.parse::<u16>() {
                if (1900..=2099).contains(&y) && start > 0 {
                    found.push((start, y));
                }
            }
        }
    }

    found
        .iter()
        .rev()
        .find(|(_, y)| *y <= 2035)
        .or_else(|| found.last())
        .map(|(_, y)| *y)
}

fn clean_title_fragment(raw: &str, keep_bare_year: bool) -> String {
    let mut s = raw.to_string();

    if let Some(m) = re_tech_cutoff().find(&s) {
        if m.start() > 0 {
            s = s[..m.start()].to_string();
        }
    }

    if let Some(m) = re_year_paren().find(&s) {
        if m.start() > 0 {
            s = s[..m.start()].to_string();
        }
    }

    if !keep_bare_year {
        if let Some(y) = extract_bare_year(&s) {
            let y_str = y.to_string();
            if let Some(idx) = s.rfind(&y_str) {
                if idx > 1 {
                    s = s[..idx].to_string();
                }
            }
        }
    }

    s = re_brackets().replace_all(&s, " ").to_string();
    s = s.replace(['_', '.'], " ");

    let trimmed = s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | ','));
    collapse_spaces(trimmed)
}

fn clean_episode_title(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return None;
    }
    if let Some(m) = re_tech_cutoff().find(&s) {
        s = s[..m.start()].to_string();
    }
    s = re_brackets().replace_all(&s, " ").to_string();
    s = s.replace(['.', '_'], " ");
    let trimmed = s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—'));
    let cleaned = collapse_spaces(trimmed);
    if cleaned.len() >= 2 {
        Some(cleaned)
    } else {
        None
    }
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn make_sort_title(title: &str) -> String {
    let lower = title.trim().to_lowercase();
    for article in ["the ", "a ", "an ", "der ", "die ", "das "] {
        if let Some(rest) = lower.strip_prefix(article) {
            if !rest.is_empty() {
                return rest.trim().to_string();
            }
        }
    }
    lower
}

pub fn slugify(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut prev_dash = false;
    for ch in title.chars() {
        let lower = ch.to_lowercase();
        for lc in lower {
            if lc.is_alphanumeric() {
                out.push(lc);
                prev_dash = false;
            } else if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn parses_standard_movie_and_franchise_collection() {
        let root = PathBuf::from(r"D:\Filme");
        let file = root.join(
            r"Der Herr Der Ringe\Der Herr Der Ringe - Die Gefährten (Special Extended Edition) (2001).mkv",
        );
        let p = parse_media_path(&root, &file, LibraryHint::Movie);
        assert_eq!(p.kind, MediaKind::Movie);
        assert_eq!(p.title, "Der Herr Der Ringe - Die Gefährten");
        assert_eq!(p.year, Some(2001));
        assert_eq!(p.collection_name.as_deref(), Some("Der Herr Der Ringe"));
        assert_eq!(p.edition.as_deref(), Some("Special Extended Edition"));
    }

    #[test]
    fn parses_genre_and_gesehen_folders() {
        let root = PathBuf::from(r"D:\Film-serie");
        let file = root.join(r"Action gesehen\Dead.of.Winter.-.Eisige.Stille.2025.1080p\Dead.of.Winter.2025.1080p.mkv");
        let p = parse_media_path(&root, &file, LibraryHint::Mixed);
        assert_eq!(p.kind, MediaKind::Movie);
        assert_eq!(p.title, "Dead of Winter");
        assert_eq!(p.year, Some(2025));
        assert_eq!(p.genres, vec!["Action"]);
        assert!(p.folder_watched_hint);
    }

    #[test]
    fn parses_blade_runner_2049_and_numeric_titles_cleanly() {
        let root = PathBuf::from("/media");
        let file = root.join("Movies/Blade Runner 2049 (2017)/Blade.Runner.2049.2017.1080p.BluRay.x265.mkv");
        let p = parse_media_path(&root, &file, LibraryHint::Mixed);
        assert_eq!(p.title, "Blade Runner 2049");
        assert_eq!(p.year, Some(2017));

        let f2 = root.join("Movies/1917.2019.2160p.UHD.BluRay.REMUX.mkv");
        let p2 = parse_media_path(&root, &f2, LibraryHint::Movie);
        assert_eq!(p2.title, "1917");
        assert_eq!(p2.year, Some(2019));
        assert_eq!(p2.source.as_deref(), Some("remux"));
    }

    #[test]
    fn parses_anime_books_audiobooks_music_musicvideos_and_canon_r5_raw() {
        let root_e = PathBuf::from(r"E:\");

        // Book (.epub with leading `!`)
        let book = parse_media_path(
            &root_e,
            &root_e.join(r"Bücher\!Ellis, Bret Easton - American Psycho.epub"),
            LibraryHint::Mixed,
        );
        assert_eq!(book.kind, MediaKind::Book);
        assert_eq!(book.artist_or_author.as_deref(), Some("Ellis, Bret Easton"));
        assert_eq!(book.title, "American Psycho");

        // Audiobook
        let ab = parse_media_path(
            &root_e,
            &root_e.join(r"Hörbücher\Timur Vermes - Er Ist Wieder Da\CD1\01 - Kapitel 1.mp3"),
            LibraryHint::Mixed,
        );
        assert_eq!(ab.kind, MediaKind::Audiobook);
        assert_eq!(ab.artist_or_author.as_deref(), Some("Timur Vermes"));
        assert_eq!(ab.title, "Er Ist Wieder Da");
        assert_eq!(ab.disc_number, Some(1));
        assert_eq!(ab.track_number, Some(1));

        // Music
        let mus = parse_media_path(
            &root_e,
            &root_e.join(r"Musik\Alligatoah\Triebwerke (2013)\03 - Willst Du.flac"),
            LibraryHint::Mixed,
        );
        assert_eq!(mus.kind, MediaKind::Music);
        assert_eq!(mus.artist_or_author.as_deref(), Some("Alligatoah"));
        assert_eq!(mus.title, "Triebwerke");
        assert_eq!(mus.year, Some(2013));
        assert_eq!(mus.track_number, Some(3));

        // Music video
        let mv = parse_media_path(
            &root_e,
            &root_e.join(r"Musikvideos\Alexander Marcus - Homo Dance.mp4"),
            LibraryHint::Mixed,
        );
        assert_eq!(mv.kind, MediaKind::MusicVideo);
        assert_eq!(mv.artist_or_author.as_deref(), Some("Alexander Marcus"));
        assert_eq!(mv.title, "Homo Dance");

        // Anime folder with comma
        let anime = parse_media_path(
            &root_e,
            &root_e.join(r"Anime, Zeichentrick, Animiert\Sousou no Frieren\[SubsPlease] Sousou no Frieren - 01 (1080p) [A1B2C3D4].mkv"),
            LibraryHint::Mixed,
        );
        assert_eq!(anime.kind, MediaKind::Anime);
        assert_eq!(anime.title, "Sousou no Frieren");
        assert_eq!(anime.episode, Some(1));

        // Camera RAW inside `2025/01 Januar/25.01.25 Shoot A/RAW/_5I_0677.CR3`
        let root_f = PathBuf::from(r"F:\Camera RAW Photos");
        let cr3 = parse_media_path(
            &root_f,
            &root_f.join(r"2025\01 Januar\25.01.25 Shoot A\RAW\_5I_0677.CR3"),
            LibraryHint::Photo,
        );
        assert_eq!(cr3.kind, MediaKind::Photo);
        assert_eq!(cr3.title, "25.01.25 Shoot A");
        assert_eq!(cr3.collection_name.as_deref(), Some("2025 / 01 Januar"));
        assert_eq!(cr3.year, Some(2025));
        assert_eq!(cr3.media_role, "raw_master");
        assert_eq!(cr3.track_number, Some(677));
        // Camera video clip inside photo folder -> MUST become `home_video`, NEVER `movie`!
        let r5_vid = parse_media_path(
            &root_f,
            &root_f.join(r"2025\11 November\19.11.25 Vacation\Videos\12.mp4"),
            LibraryHint::Photo,
        );
        assert_eq!(r5_vid.kind, MediaKind::HomeVideo);
        assert_eq!(r5_vid.title, "19.11.25 Vacation");
        assert_eq!(r5_vid.collection_name.as_deref(), Some("2025 / 11 November"));
        assert_eq!(r5_vid.year, Some(2025));
        assert_eq!(r5_vid.track_number, Some(12));
        assert_eq!(r5_vid.canonical_key, "home_video:2025/11-november/19-11-25-vacation");

        // Extracted camera WAV audio inside F:\Camera RAW Photos -> Audio (NOT Musik!)
        let r5_wav = parse_media_path(
            &root_f,
            &root_f.join(r"2024\11 November\07.11.2024 Live Session\Video\IMG_7992 Audio Extrahiert.wav"),
            LibraryHint::Photo,
        );
        assert_eq!(r5_wav.kind, MediaKind::Audio);
        assert_eq!(r5_wav.title, "07.11.2024 Live Session");
        assert_eq!(r5_wav.collection_name.as_deref(), Some("2024 / 11 November"));
        assert_eq!(r5_wav.year, Some(2024));
        assert_eq!(r5_wav.canonical_key, "audio:2024/11-november/07-11-2024-live-session");

        // Regular music tracks with "Recording" / "Diktator" / "Tonspur" in E:\Musik stay Music!
        let metal = parse_media_path(
            &root_e,
            &root_e.join(r"Musik\Amon Amarth\Once Sent from the Golden Hall [Sunlight Recording][].mp3"),
            LibraryHint::Mixed,
        );
        assert_eq!(metal.kind, MediaKind::Music);
        let dikt = parse_media_path(
            &root_e,
            &root_e.join(r"Musik\Nachtmahr\Tanzdiktator.mp3"),
            LibraryHint::Mixed,
        );
        assert_eq!(dikt.kind, MediaKind::Music);
        let ton = parse_media_path(
            &root_e,
            &root_e.join(r"Musik\BBou\Legospielen feat. Tonspur.mp3"),
            LibraryHint::Mixed,
        );
        assert_eq!(ton.kind, MediaKind::Music);
    }

    #[test]
    fn groups_all_real_world_anime_and_series_episode_patterns() {
        let root_e = PathBuf::from(r"E:\");
        let root_g = PathBuf::from(r"G:\Serien");
        let root_d = PathBuf::from(r"D:\Film-serie");

        // 1. Shin Chan E067 & E068 -> SAME single Anime card
        let sc1 = parse_media_path(&root_e, &root_e.join(r"Anime_Collection\ShinChan\Shin.Chan.E067.German.dTV.XviD-BS.AE.avi"), LibraryHint::Mixed);
        let sc2 = parse_media_path(&root_e, &root_e.join(r"Anime_Collection\ShinChan\Shin.Chan.E068.German.dTV.XviD-BS.AE.avi"), LibraryHint::Mixed);
        assert_eq!(sc1.canonical_key, "anime:shinchan");
        assert_eq!(sc1.canonical_key, sc2.canonical_key);
        assert_eq!(sc1.episode, Some(67));
        assert_eq!(sc2.episode, Some(68));

        // 2. elfen_lied_-_01.mkv -> grouped under Elfenlied
        let el1 = parse_media_path(&root_e, &root_e.join(r"Anime_Collection\Elfenlied\elfen_lied_-_01.mkv"), LibraryHint::Mixed);
        let el2 = parse_media_path(&root_e, &root_e.join(r"Anime_Collection\Elfenlied\elfen_lied_-_02.mkv"), LibraryHint::Mixed);
        assert_eq!(el1.canonical_key, "anime:elfenlied");
        assert_eq!(el1.canonical_key, el2.canonical_key);
        assert_eq!(el1.episode, Some(1));
        assert_eq!(el2.episode, Some(2));

        // 3. Stargate SG1 nested folder with `E01 & E02` and `E06 - 200`
        let sg1 = parse_media_path(&root_g, &root_g.join(r"Stargate\Stargate SG1\Staffel 8\E01 & E02 - Neue Machtverhaeltnisse Teil 1 - 2.avi"), LibraryHint::Series);
        let sg2 = parse_media_path(&root_g, &root_g.join(r"Stargate\Stargate SG1\Staffel 10\E06 - 200.avi"), LibraryHint::Series);
        assert_eq!(sg1.canonical_key, "series:stargate-sg1");
        assert_eq!(sg2.canonical_key, "series:stargate-sg1");
        assert_eq!(sg1.season, Some(8));
        assert_eq!(sg1.episode, Some(1));
        assert_eq!(sg1.episode_end, Some(2));
        assert_eq!(sg2.season, Some(10));
        assert_eq!(sg2.episode, Some(6));

        // 4. Irgendwie und Sowieso `E01 - Ringo.avi`
        let ius = parse_media_path(&root_g, &root_g.join(r"Irgendwie und Sowieso\E01 - Ringo.avi"), LibraryHint::Series);
        assert_eq!(ius.canonical_key, "series:irgendwie-und-sowieso");
        assert_eq!(ius.episode, Some(1));

        // 5. Death Note `36 - 1.28 28.1.avi`, Mushishi `025S.mkv`, High School DxD `S001.mp4`, DuckTales `99a`
        let dn = parse_media_path(&root_e, &root_e.join(r"Anime, Zeichentrick, Animiert\Death Note\36 - 1.28 28.1.avi"), LibraryHint::Mixed);
        assert_eq!(dn.canonical_key, "anime:death-note");
        assert_eq!(dn.episode, Some(36));

        let mush = parse_media_path(&root_e, &root_e.join(r"Anime, Zeichentrick, Animiert\Mushishi\025S.mkv"), LibraryHint::Mixed);
        assert_eq!(mush.canonical_key, "anime:mushishi");
        assert_eq!(mush.season, Some(0));
        assert_eq!(mush.episode, Some(25));

        let dxd = parse_media_path(&root_e, &root_e.join(r"Anime, Zeichentrick, Animiert\High School DxD\S001.mp4"), LibraryHint::Mixed);
        assert_eq!(dxd.canonical_key, "anime:high-school-dxd");
        assert_eq!(dxd.season, Some(0));
        assert_eq!(dxd.episode, Some(1));

        let duck = parse_media_path(&root_e, &root_e.join(r"Anime, Zeichentrick, Animiert\DuckTales\99a (99) Die goldene Gans (Teil 1) (german).mkv"), LibraryHint::Mixed);
        assert_eq!(duck.canonical_key, "anime:ducktales");
        assert_eq!(duck.episode, Some(99));

        // 6. Die Simpsons `Die Simpsons Staffel 2/Die 24 Stunden-Frist.avi`
        let simp = parse_media_path(&root_e, &root_e.join(r"Anime, Zeichentrick, Animiert\Die Simpsons\Die Simpsons Staffel 2\Die 24 Stunden-Frist.avi"), LibraryHint::Mixed);
        assert_eq!(simp.canonical_key, "anime:die-simpsons");
        assert_eq!(simp.season, Some(2));

        // 7. Nested scene episode folder `Anime gesehen/Hunter.x.Hunter.S01/Hunter.x.Hunter.E073.../stars-hunter.x.hunter.e073.480p.mkv`
        let hxh = parse_media_path(&root_d, &root_d.join(r"Anime gesehen\Hunter.x.Hunter.S01\Hunter.x.Hunter.E073.Wahnsinn.x.und.x.Klarer.Verstand.German.2011.ANiME.DL.BDRiP.x264-STARS\stars-hunter.x.hunter.e073.480p.mkv"), LibraryHint::Mixed);
        assert_eq!(hxh.kind, MediaKind::Anime);
        assert_eq!(hxh.canonical_key, "anime:hunter-x-hunter");
        assert_eq!(hxh.season, Some(1));
        assert_eq!(hxh.episode, Some(73));
    }

    #[test]
    fn parses_external_subtitles_and_languages() {
        let sub = parse_subtitle_for_video(
            "[SubsPlease] Sousou no Frieren - 01 (1080p)",
            Path::new("[SubsPlease] Sousou no Frieren - 01 (1080p).de.forced.ass"),
        )
        .unwrap();
        assert_eq!(sub.format, "ass");
        assert_eq!(sub.language_code.as_deref(), Some("deu"));
        assert!(sub.is_forced);
    }
}
