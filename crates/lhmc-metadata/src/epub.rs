use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::audio_tag::detect_image_ext;

const MAX_EPUB_TEXT_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB ZIP-bomb cap for XML/XHTML/NCX
const MAX_EPUB_ASSET_BYTES: u64 = 12 * 1024 * 1024; // 12 MiB ZIP-bomb cap for images/covers

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EpubMetadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<u16>,
    pub cover_bytes: Option<(String, Vec<u8>)>, // (extension, bytes)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpubChapterInfo {
    pub index: usize,
    pub title: String,
    pub href: String,
    /// Visible stripped text length in characters, used for accurate book-wide progress %
    /// (prevents tiny cover/title pages from inflating progress to 50% at chapter 1!).
    pub text_chars: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpubReaderManifest {
    pub title: String,
    pub author: Option<String>,
    pub language: Option<String>,
    pub chapter_count: usize,
    /// Total visible stripped text length across all spine items.
    pub total_text_chars: usize,
    pub chapters: Vec<EpubChapterInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpubChapterContent {
    pub index: usize,
    pub title: String,
    pub chapter_count: usize,
    pub html: String,
}

/// Reads metadata (`title`, `creator`, `description`, `language`, `cover`) directly from an `.epub`
/// archive without unpacking it to disk, protected against ZIP bombs.
pub fn parse_epub(path: &Path, extract_cover: bool) -> Option<EpubMetadata> {
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;

    // 1. Locate OPF path in META-INF/container.xml
    let container_xml = read_zip_text(&mut archive, "META-INF/container.xml")?;
    let opf_path = extract_attr(&container_xml, "full-path")?;
    let opf_xml = read_zip_text_case_insensitive(&mut archive, &opf_path)?;

    let opf_dir = opf_path
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default();

    let title = extract_xml_tag(&opf_xml, "dc:title").or_else(|| extract_xml_tag(&opf_xml, "title"));
    let author =
        extract_xml_tag(&opf_xml, "dc:creator").or_else(|| extract_xml_tag(&opf_xml, "creator"));
    let description = extract_xml_tag(&opf_xml, "dc:description").map(|d| strip_html_tags(&d));
    let language = extract_xml_tag(&opf_xml, "dc:language");
    let publisher = extract_xml_tag(&opf_xml, "dc:publisher");
    let year = extract_xml_tag(&opf_xml, "dc:date").and_then(|d| {
        d.chars()
            .take(4)
            .collect::<String>()
            .parse::<u16>()
            .ok()
            .filter(|y| (1400..=2099).contains(y))
    });

    let cover_bytes = if extract_cover {
        extract_epub_cover(&mut archive, &opf_dir, &opf_xml)
    } else {
        None
    };

    Some(EpubMetadata {
        title,
        author,
        description,
        language,
        publisher,
        year,
        cover_bytes,
    })
}

/// Parses an `.epub` archive's reading order (`<spine>`) and Table of Contents (`toc.ncx` / EPUB3 `nav`)
/// for instant, zero-download in-browser reading!
pub fn read_epub_manifest(path: &Path) -> Option<EpubReaderManifest> {
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let parsed = parse_epub_structure(&mut archive)?;

    let mut total_text_chars = 0usize;
    let mut chapters: Vec<EpubChapterInfo> = Vec::with_capacity(parsed.spine_paths.len());
    for (idx, zp) in parsed.spine_paths.iter().enumerate() {
        let title = parsed
            .toc_titles
            .get(&zp.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| format!("Kapitel {}", idx + 1));
        let text_chars = read_zip_text_case_insensitive(&mut archive, zp)
            .map(|raw| count_visible_html_chars(&raw))
            .unwrap_or(0);
        total_text_chars = total_text_chars.saturating_add(text_chars);
        chapters.push(EpubChapterInfo {
            index: idx,
            title,
            href: zp.clone(),
            text_chars,
        });
    }

    Some(EpubReaderManifest {
        title: parsed.title,
        author: parsed.author,
        language: parsed.language,
        chapter_count: chapters.len(),
        total_text_chars,
        chapters,
    })
}

/// Reads and strictly sanitizes a single chapter (`index`) from an `.epub` archive, rewriting relative
/// image URLs to `/api/v1/books/{file_id}/asset/...` and converting internal chapter links safely.
pub fn read_epub_chapter(
    path: &Path,
    chapter_idx: usize,
    file_id: &str,
) -> Option<EpubChapterContent> {
    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let parsed = parse_epub_structure(&mut archive)?;
    let chapter_count = parsed.spine_paths.len();
    let chapter_zip_path = parsed.spine_paths.get(chapter_idx)?;

    let raw_html = read_zip_text_case_insensitive(&mut archive, chapter_zip_path)?;
    let chapter_dir = chapter_zip_path
        .rsplit_once('/')
        .map(|(d, _)| d)
        .unwrap_or("");

    let toc_title = parsed.toc_titles.get(&chapter_zip_path.to_ascii_lowercase()).cloned();
    let heading_fallback = extract_first_heading(&raw_html);
    let title = toc_title
        .or(heading_fallback)
        .unwrap_or_else(|| format!("Kapitel {}", chapter_idx + 1));

    let body = extract_body_inner_html(&raw_html);
    let sanitized = sanitize_epub_html(&body, chapter_dir, file_id, &parsed.spine_index_map);

    Some(EpubChapterContent {
        index: chapter_idx,
        title,
        chapter_count,
        html: sanitized,
    })
}

/// Reads an embedded raster image asset from an `.epub` archive (strictly allowlisted raster image types;
/// blocks SVG/HTML/JS assets to prevent XSS inside asset endpoints).
pub fn read_epub_asset(path: &Path, asset_rel_path: &str) -> Option<(Vec<u8>, &'static str)> {
    let norm = normalize_zip_path(&percent_decode(asset_rel_path));
    if norm.is_empty() {
        return None;
    }
    let ext = norm
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif") {
        return None;
    }

    let file = File::open(path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let bytes = read_zip_bytes_case_insensitive(&mut archive, &norm, MAX_EPUB_ASSET_BYTES)?;
    // Verify image magic bytes (or allow avif/gif headers cleanly)
    let mime = match detect_image_ext(&bytes) {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg") => "image/jpeg",
        _ if ext == "gif" && bytes.starts_with(b"GIF8") => "image/gif",
        _ if ext == "avif" && bytes.len() > 12 => "image/avif",
        _ => return None,
    };
    Some((bytes, mime))
}

// ============================================================================
// EPUB STRUCTURE (OPF MANIFEST, SPINE, NCX & EPUB3 NAV TOC)
// ============================================================================

struct ParsedEpubStructure {
    title: String,
    author: Option<String>,
    language: Option<String>,
    spine_paths: Vec<String>,
    spine_index_map: HashMap<String, usize>,
    toc_titles: HashMap<String, String>,
}

fn parse_epub_structure(archive: &mut ZipArchive<File>) -> Option<ParsedEpubStructure> {
    let container_xml = read_zip_text(archive, "META-INF/container.xml")?;
    let opf_path = extract_attr(&container_xml, "full-path")?;
    let opf_xml = read_zip_text_case_insensitive(archive, &opf_path)?;
    let opf_dir = opf_path
        .rsplit_once('/')
        .map(|(dir, _)| dir.to_string())
        .unwrap_or_default();

    let title = extract_xml_tag(&opf_xml, "dc:title")
        .or_else(|| extract_xml_tag(&opf_xml, "title"))
        .unwrap_or_else(|| "E-Book".into());
    let author =
        extract_xml_tag(&opf_xml, "dc:creator").or_else(|| extract_xml_tag(&opf_xml, "creator"));
    let language = extract_xml_tag(&opf_xml, "dc:language");

    // 1. Parse <manifest> items
    let mut manifest: HashMap<String, (String, String, String)> = HashMap::new(); // id -> (zip_path, media_type, props)
    let mut ncx_path: Option<String> = None;
    let mut nav_path: Option<String> = None;

    for cap in re_manifest_item().captures_iter(&opf_xml) {
        let attrs = &cap[1];
        let Some(id) = extract_attr(attrs, "id") else {
            continue;
        };
        let Some(href) = extract_attr(attrs, "href") else {
            continue;
        };
        let media_type = extract_attr(attrs, "media-type").unwrap_or_default();
        let props = extract_attr(attrs, "properties").unwrap_or_default();
        let decoded = percent_decode(&href);
        let zip_path = resolve_relative_zip_path(&opf_dir, &decoded);

        if props.split_whitespace().any(|p| p == "nav") {
            nav_path = Some(zip_path.clone());
        }
        if media_type.contains("dtbncx") || zip_path.to_ascii_lowercase().ends_with(".ncx") {
            ncx_path = Some(zip_path.clone());
        }
        manifest.insert(id, (zip_path, media_type, props));
    }

    // 2. Parse <spine> reading order
    let mut spine_paths: Vec<String> = Vec::new();
    for cap in re_spine_itemref().captures_iter(&opf_xml) {
        let attrs = &cap[1];
        if let Some(idref) = extract_attr(attrs, "idref") {
            if let Some((zp, media_type, _)) = manifest.get(&idref) {
                let mt_lower = media_type.to_ascii_lowercase();
                if (mt_lower.contains("html")
                    || mt_lower.contains("xml")
                    || zp.to_ascii_lowercase().ends_with(".xhtml")
                    || zp.to_ascii_lowercase().ends_with(".html")
                    || zp.to_ascii_lowercase().ends_with(".htm"))
                    && !spine_paths.iter().any(|p| p.eq_ignore_ascii_case(zp))
                {
                    spine_paths.push(zp.clone());
                }
            }
        }
    }

    // Fallback if OPF had empty/unusual spine: gather HTML/XHTML files in archive order
    if spine_paths.is_empty() {
        for i in 0..archive.len() {
            if let Ok(entry) = archive.by_index(i) {
                let Ok(raw_name) = entry.name() else {
                    continue;
                };
                let name = normalize_zip_path(&raw_name);
                let lower = name.to_ascii_lowercase();
                if (lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm"))
                    && !lower.contains("toc")
                {
                    spine_paths.push(name);
                }
            }
        }
        spine_paths.sort();
    }

    if spine_paths.is_empty() {
        return None;
    }

    let spine_index_map: HashMap<String, usize> = spine_paths
        .iter()
        .enumerate()
        .map(|(idx, p)| (p.to_ascii_lowercase(), idx))
        .collect();

    // 3. Parse Table of Contents titles (EPUB3 nav doc first, then EPUB2 toc.ncx)
    let mut toc_titles: HashMap<String, String> = HashMap::new();
    if let Some(ref np) = nav_path {
        if let Some(nav_html) = read_zip_text_case_insensitive(archive, np) {
            let nav_dir = np.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            parse_epub3_nav_toc(&nav_html, nav_dir, &mut toc_titles);
        }
    }
    if let Some(ref ncx) = ncx_path {
        if let Some(ncx_xml) = read_zip_text_case_insensitive(archive, ncx) {
            let ncx_dir = ncx.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
            parse_ncx_toc(&ncx_xml, ncx_dir, &mut toc_titles);
        }
    }

    Some(ParsedEpubStructure {
        title,
        author,
        language,
        spine_paths,
        spine_index_map,
        toc_titles,
    })
}

fn parse_ncx_toc(ncx_xml: &str, ncx_dir: &str, out: &mut HashMap<String, String>) {
    static RE_NAVPOINT: OnceLock<Regex> = OnceLock::new();
    let re = RE_NAVPOINT.get_or_init(|| {
        Regex::new(r"(?is)<navLabel[^>]*>.*?<text[^>]*>(.*?)</text>.*?</navLabel>\s*<content\b([^>]+)/?>")
            .unwrap()
    });
    for cap in re.captures_iter(ncx_xml) {
        let label = decode_xml_entities(&strip_html_tags(&cap[1]));
        if label.is_empty() {
            continue;
        }
        if let Some(src) = extract_attr(&cap[2], "src") {
            let base = src.split('#').next().unwrap_or("");
            if base.is_empty() {
                continue;
            }
            let zp = resolve_relative_zip_path(ncx_dir, &percent_decode(base));
            out.entry(zp.to_ascii_lowercase()).or_insert(label);
        }
    }
}

fn parse_epub3_nav_toc(nav_html: &str, nav_dir: &str, out: &mut HashMap<String, String>) {
    static RE_ANCHOR: OnceLock<Regex> = OnceLock::new();
    let re = RE_ANCHOR
        .get_or_init(|| Regex::new(r#"(?is)<a\b[^>]*href\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a>"#).unwrap());
    for cap in re.captures_iter(nav_html) {
        let href = cap[1].trim();
        let label = decode_xml_entities(&strip_html_tags(&cap[2]));
        if label.is_empty() || href.is_empty() {
            continue;
        }
        let base = href.split('#').next().unwrap_or("");
        if base.is_empty() {
            continue;
        }
        let zp = resolve_relative_zip_path(nav_dir, &percent_decode(base));
        out.entry(zp.to_ascii_lowercase()).or_insert(label);
    }
}

// ============================================================================
// STRICT SERVER-SIDE HTML SANITIZATION & ASSET REWRITING
// ============================================================================

fn extract_body_inner_html(raw: &str) -> String {
    static RE_BODY: OnceLock<Regex> = OnceLock::new();
    let re = RE_BODY.get_or_init(|| Regex::new(r"(?is)<body\b[^>]*>(.*)</body>").unwrap());
    if let Some(cap) = re.captures(raw) {
        cap[1].to_string()
    } else {
        raw.to_string()
    }
}

fn extract_first_heading(raw: &str) -> Option<String> {
    static RE_H: OnceLock<Regex> = OnceLock::new();
    let re = RE_H.get_or_init(|| Regex::new(r"(?is)<h[1-3]\b[^>]*>(.*?)</h[1-3]>").unwrap());
    let cap = re.captures(raw)?;
    let txt = decode_xml_entities(&strip_html_tags(&cap[1]));
    if txt.len() >= 2 && txt.len() <= 140 {
        Some(txt)
    } else {
        None
    }
}

fn sanitize_epub_html(
    body_html: &str,
    chapter_dir: &str,
    file_id: &str,
    spine_index_map: &HashMap<String, usize>,
) -> String {
    static RE_DANGEROUS_BLOCKS: OnceLock<Vec<Regex>> = OnceLock::new();
    static RE_DANGEROUS_VOID: OnceLock<Regex> = OnceLock::new();
    static RE_XML_DECL: OnceLock<Regex> = OnceLock::new();
    static RE_COMMENTS: OnceLock<Regex> = OnceLock::new();
    static RE_EVENT_ATTR: OnceLock<Regex> = OnceLock::new();
    static RE_STYLE_ATTR: OnceLock<Regex> = OnceLock::new();
    static RE_BAD_URI: OnceLock<Regex> = OnceLock::new();
    static RE_IMG_TAG: OnceLock<Regex> = OnceLock::new();
    static RE_SVG_IMAGE: OnceLock<Regex> = OnceLock::new();
    static RE_LINK_HREF: OnceLock<Regex> = OnceLock::new();

    // 1. Remove dangerous paired blocks completely (O(n) linear-time regexes without backreferences!)
    let re_blocks = RE_DANGEROUS_BLOCKS.get_or_init(|| {
        [
            "script", "style", "iframe", "object", "embed", "applet", "noscript", "template",
            "form", "textarea", "select", "head", "title",
        ]
        .iter()
        .map(|tag| Regex::new(&format!(r"(?is)<{tag}\b[^>]*>.*?</{tag}>")).unwrap())
        .collect()
    });
    let mut s = body_html.to_string();
    for re in re_blocks {
        s = re.replace_all(&s, "").to_string();
    }

    // 2. Remove self-closing / void dangerous tags
    let re_void = RE_DANGEROUS_VOID.get_or_init(|| {
        Regex::new(r"(?is)</?(script|style|iframe|object|embed|applet|meta|link|base|input|button|form)\b[^>]*/?>").unwrap()
    });
    s = re_void.replace_all(&s, "").to_string();

    // 3. Remove XML processing instructions & HTML comments
    let re_xml = RE_XML_DECL.get_or_init(|| Regex::new(r"(?is)<\?.*?\?>|<!DOCTYPE[^>]*>").unwrap());
    s = re_xml.replace_all(&s, "").to_string();
    let re_comments = RE_COMMENTS.get_or_init(|| Regex::new(r"(?is)<!--.*?-->").unwrap());
    s = re_comments.replace_all(&s, "").to_string();

    // 4. Strip ALL inline event handlers (`onclick=`, `onerror=`, `onload=`, etc.) and `srcdoc=`
    let re_events = RE_EVENT_ATTR.get_or_init(|| {
        Regex::new(r#"(?is)\s+(?:on[a-z0-9_]+|srcdoc|formaction)\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#).unwrap()
    });
    s = re_events.replace_all(&s, "").to_string();

    // 5. Strip inline `style="..."` so OLED Dark / Sepia / Light reader themes stay 100% readable!
    let re_style = RE_STYLE_ATTR
        .get_or_init(|| Regex::new(r#"(?is)\s+style\s*=\s*(?:"[^"]*"|'[^']*')"#).unwrap());
    s = re_style.replace_all(&s, "").to_string();

    // 6. Rewrite `<img src="...">` relative paths to `/api/v1/books/{file_id}/asset/...`
    let re_img = RE_IMG_TAG
        .get_or_init(|| Regex::new(r#"(?is)(<img\b[^>]*\bsrc\s*=\s*)(["'])([^"']+)(["'])"#).unwrap());
    s = re_img
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let prefix = &caps[1];
            let raw_src = caps[3].trim();
            if let Some(asset_url) = build_safe_book_asset_url(chapter_dir, raw_src, file_id) {
                format!("{prefix}\"{asset_url}\"")
            } else {
                format!("{prefix}\"\"")
            }
        })
        .to_string();

    // 7. Convert SVG `<image xlink:href="...">` (super common for EPUB cover pages!) into safe `<img>`
    let re_svg_img = RE_SVG_IMAGE.get_or_init(|| {
        Regex::new(r#"(?is)<image\b[^>]*(?:xlink:)?href\s*=\s*["']([^"']+)["'][^>]*/?>(?:</image>)?"#)
            .unwrap()
    });
    s = re_svg_img
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let raw_href = caps[1].trim();
            if let Some(asset_url) = build_safe_book_asset_url(chapter_dir, raw_href, file_id) {
                format!("<img class=\"epub-cover-img\" src=\"{asset_url}\" alt=\"Illustration\" />")
            } else {
                String::new()
            }
        })
        .to_string();

    // 8. Rewrite `<a href="...">`: internal chapter jumps become `data-epub-chapter="{idx}"`, external links blocked or sanitized
    let re_href = RE_LINK_HREF
        .get_or_init(|| Regex::new(r#"(?is)(<a\b[^>]*)\bhref\s*=\s*(["'])([^"']*)(["'])"#).unwrap());
    s = re_href
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let prefix = &caps[1];
            let raw_href = caps[3].trim();
            let lower = raw_href.to_ascii_lowercase();
            if lower.starts_with("javascript:")
                || lower.starts_with("vbscript:")
                || lower.starts_with("data:")
            {
                return format!("{prefix}href=\"#\"");
            }
            if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
                let escaped = raw_href.replace('"', "&quot;");
                return format!("{prefix}href=\"{escaped}\" target=\"_blank\" rel=\"noopener noreferrer\"");
            }
            if let Some(anchor) = raw_href.strip_prefix('#') {
                return format!("{prefix}href=\"#\" data-epub-anchor=\"{}\"", anchor.replace('"', ""));
            }
            let base = raw_href.split('#').next().unwrap_or("");
            let resolved = resolve_relative_zip_path(chapter_dir, &percent_decode(base));
            if let Some(&target_idx) = spine_index_map.get(&resolved.to_ascii_lowercase()) {
                return format!("{prefix}href=\"#\" data-epub-chapter=\"{target_idx}\"");
            }
            format!("{prefix}href=\"#\"")
        })
        .to_string();

    // 9. Final defense-in-depth sweep against any remaining javascript:/vbscript:/data:text URIs
    let re_bad = RE_BAD_URI.get_or_init(|| {
        Regex::new(r#"(?is)(?:javascript|vbscript)\s*:|data\s*:\s*(?:text/html|application/)"#).unwrap()
    });
    re_bad.replace_all(&s, "blocked:").to_string()
}

fn build_safe_book_asset_url(chapter_dir: &str, raw_src: &str, file_id: &str) -> Option<String> {
    let lower = raw_src.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("javascript:")
        || lower.starts_with("data:")
    {
        return None;
    }
    let clean = raw_src.split('#').next()?.split('?').next()?;
    let resolved = resolve_relative_zip_path(chapter_dir, &percent_decode(clean));
    if resolved.is_empty() {
        return None;
    }
    let encoded = resolved
        .split('/')
        .map(percent_encode_path_segment)
        .collect::<Vec<_>>()
        .join("/");
    Some(format!("/api/v1/books/{file_id}/asset/{encoded}"))
}

fn percent_encode_path_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len() * 2);
    for b in seg.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn resolve_relative_zip_path(base_dir: &str, rel: &str) -> String {
    let clean = rel.trim_start_matches('/');
    if base_dir.is_empty() {
        normalize_zip_path(clean)
    } else {
        normalize_zip_path(&format!("{base_dir}/{clean}"))
    }
}

// ============================================================================
// COVER EXTRACTION & BOUNDED ZIP HELPERS
// ============================================================================

fn extract_epub_cover(
    archive: &mut ZipArchive<File>,
    opf_dir: &str,
    opf_xml: &str,
) -> Option<(String, Vec<u8>)> {
    if let Some(href) = find_cover_href(opf_xml) {
        let decoded = percent_decode(&href);
        let candidates = build_zip_candidates(opf_dir, &decoded, &href);
        for cand in candidates {
            if let Some(bytes) =
                read_zip_bytes_case_insensitive(archive, &cand, MAX_EPUB_ASSET_BYTES)
            {
                if let Some(ext) = detect_image_ext(&bytes) {
                    return Some((ext.to_string(), bytes));
                }
            }
        }
    }

    // Fallback: scan archive entries directly for cover/titel/front image or largest single image
    let mut best_named: Option<(String, u64)> = None;
    let mut all_images: Vec<(String, u64)> = Vec::new();
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let name = raw_name.into_owned();
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".jpg")
            && !lower.ends_with(".jpeg")
            && !lower.ends_with(".png")
            && !lower.ends_with(".webp")
        {
            continue;
        }
        let sz = entry.size();
        if !(512..=MAX_EPUB_ASSET_BYTES).contains(&sz) {
            continue;
        }
        if (lower.contains("cover")
            || lower.contains("titel")
            || lower.contains("front")
            || lower.contains("jacket"))
            && best_named.as_ref().map(|(_, s)| sz > *s).unwrap_or(true)
        {
            best_named = Some((name.clone(), sz));
        }
        all_images.push((name, sz));
    }

    let chosen = best_named.map(|(n, _)| n).or_else(|| {
        if !all_images.is_empty() && all_images.len() <= 8 {
            all_images.into_iter().max_by_key(|(_, s)| *s).map(|(n, _)| n)
        } else {
            None
        }
    })?;

    let bytes = read_zip_bytes(archive, &chosen, MAX_EPUB_ASSET_BYTES)?;
    let ext = detect_image_ext(&bytes)?;
    Some((ext.to_string(), bytes))
}

fn build_zip_candidates(opf_dir: &str, decoded_href: &str, raw_href: &str) -> Vec<String> {
    let mut out = Vec::new();
    for h in [decoded_href, raw_href] {
        let clean_h = h.trim_start_matches('/');
        if !opf_dir.is_empty() {
            out.push(normalize_zip_path(&format!("{opf_dir}/{clean_h}")));
        }
        out.push(normalize_zip_path(clean_h));
    }
    out
}

fn normalize_zip_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in normalized.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn read_bounded_bytes(mut reader: impl Read, max_bytes: u64) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    reader.by_ref().take(max_bytes + 1).read_to_end(&mut buf).ok()?;
    if (buf.len() as u64) > max_bytes {
        return None;
    }
    Some(buf)
}

fn decode_text_lossy(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(err) => {
            // Clean Windows-1252 / ISO-8859-1 fallback for older German EPUB2 files
            err.into_bytes()
                .into_iter()
                .map(|b| match b {
                    0x80 => '€',
                    0x82 => '‚',
                    0x84 => '„',
                    0x85 => '…',
                    0x91 => '‘',
                    0x92 => '’',
                    0x93 => '“',
                    0x94 => '”',
                    0x96 => '–',
                    0x97 => '—',
                    other => other as char,
                })
                .collect()
        }
    }
}

fn read_zip_bytes(archive: &mut ZipArchive<File>, name: &str, max_bytes: u64) -> Option<Vec<u8>> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > max_bytes {
        return None;
    }
    read_bounded_bytes(entry, max_bytes)
}

fn read_zip_bytes_case_insensitive(
    archive: &mut ZipArchive<File>,
    name: &str,
    max_bytes: u64,
) -> Option<Vec<u8>> {
    if let Some(b) = read_zip_bytes(archive, name, max_bytes) {
        return Some(b);
    }
    let target = name.to_ascii_lowercase();
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        if raw_name.to_ascii_lowercase() == target {
            if entry.size() > max_bytes {
                return None;
            }
            return read_bounded_bytes(entry, max_bytes);
        }
    }
    None
}

fn read_zip_text(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let bytes = read_zip_bytes(archive, name, MAX_EPUB_TEXT_BYTES)?;
    Some(decode_text_lossy(bytes))
}

fn read_zip_text_case_insensitive(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let bytes = read_zip_bytes_case_insensitive(archive, name, MAX_EPUB_TEXT_BYTES)?;
    Some(decode_text_lossy(bytes))
}

fn re_manifest_item() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<item\b([^>]+)/?>").unwrap())
}

fn re_spine_itemref() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?is)<itemref\b([^>]+)/?>").unwrap())
}

fn extract_attr(xml: &str, attr: &str) -> Option<String> {
    static RE_FULL_PATH: OnceLock<Regex> = OnceLock::new();
    static RE_NAME: OnceLock<Regex> = OnceLock::new();
    static RE_CONTENT: OnceLock<Regex> = OnceLock::new();
    static RE_MEDIA_TYPE: OnceLock<Regex> = OnceLock::new();
    static RE_HREF: OnceLock<Regex> = OnceLock::new();
    static RE_PROPERTIES: OnceLock<Regex> = OnceLock::new();
    static RE_ID: OnceLock<Regex> = OnceLock::new();
    static RE_IDREF: OnceLock<Regex> = OnceLock::new();
    static RE_SRC: OnceLock<Regex> = OnceLock::new();

    let re = match attr {
        "full-path" => RE_FULL_PATH
            .get_or_init(|| Regex::new(r#"full-path\s*=\s*["']([^"']+)["']"#).unwrap()),
        "name" => RE_NAME.get_or_init(|| Regex::new(r#"\bname\s*=\s*["']([^"']+)["']"#).unwrap()),
        "content" => RE_CONTENT
            .get_or_init(|| Regex::new(r#"\bcontent\s*=\s*["']([^"']+)["']"#).unwrap()),
        "media-type" => RE_MEDIA_TYPE
            .get_or_init(|| Regex::new(r#"media-type\s*=\s*["']([^"']+)["']"#).unwrap()),
        "href" => RE_HREF.get_or_init(|| Regex::new(r#"\bhref\s*=\s*["']([^"']+)["']"#).unwrap()),
        "properties" => RE_PROPERTIES
            .get_or_init(|| Regex::new(r#"\bproperties\s*=\s*["']([^"']+)["']"#).unwrap()),
        "id" => RE_ID.get_or_init(|| Regex::new(r#"\bid\s*=\s*["']([^"']+)["']"#).unwrap()),
        "idref" => {
            RE_IDREF.get_or_init(|| Regex::new(r#"\bidref\s*=\s*["']([^"']+)["']"#).unwrap())
        }
        "src" => RE_SRC.get_or_init(|| Regex::new(r#"\bsrc\s*=\s*["']([^"']+)["']"#).unwrap()),
        _ => return None,
    };
    re.captures(xml)?
        .get(1)
        .map(|m| decode_xml_entities(m.as_str().trim()))
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    static RE_DC_TITLE: OnceLock<Regex> = OnceLock::new();
    static RE_TITLE: OnceLock<Regex> = OnceLock::new();
    static RE_DC_CREATOR: OnceLock<Regex> = OnceLock::new();
    static RE_CREATOR: OnceLock<Regex> = OnceLock::new();
    static RE_DC_DESC: OnceLock<Regex> = OnceLock::new();
    static RE_DC_LANG: OnceLock<Regex> = OnceLock::new();
    static RE_DC_PUB: OnceLock<Regex> = OnceLock::new();
    static RE_DC_DATE: OnceLock<Regex> = OnceLock::new();

    let re = match tag {
        "dc:title" => RE_DC_TITLE
            .get_or_init(|| Regex::new(r"(?is)<dc:title(?:\s[^>]*)?>\s*(.*?)\s*</dc:title>").unwrap()),
        "title" => RE_TITLE
            .get_or_init(|| Regex::new(r"(?is)<title(?:\s[^>]*)?>\s*(.*?)\s*</title>").unwrap()),
        "dc:creator" => RE_DC_CREATOR.get_or_init(|| {
            Regex::new(r"(?is)<dc:creator(?:\s[^>]*)?>\s*(.*?)\s*</dc:creator>").unwrap()
        }),
        "creator" => RE_CREATOR
            .get_or_init(|| Regex::new(r"(?is)<creator(?:\s[^>]*)?>\s*(.*?)\s*</creator>").unwrap()),
        "dc:description" => RE_DC_DESC.get_or_init(|| {
            Regex::new(r"(?is)<dc:description(?:\s[^>]*)?>\s*(.*?)\s*</dc:description>").unwrap()
        }),
        "dc:language" => RE_DC_LANG.get_or_init(|| {
            Regex::new(r"(?is)<dc:language(?:\s[^>]*)?>\s*(.*?)\s*</dc:language>").unwrap()
        }),
        "dc:publisher" => RE_DC_PUB.get_or_init(|| {
            Regex::new(r"(?is)<dc:publisher(?:\s[^>]*)?>\s*(.*?)\s*</dc:publisher>").unwrap()
        }),
        "dc:date" => RE_DC_DATE
            .get_or_init(|| Regex::new(r"(?is)<dc:date(?:\s[^>]*)?>\s*(.*?)\s*</dc:date>").unwrap()),
        _ => return None,
    };

    let raw = re.captures(xml)?.get(1)?.as_str().trim();
    let decoded = decode_xml_entities(raw);
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn find_cover_href(opf_xml: &str) -> Option<String> {
    static RE_META: OnceLock<Regex> = OnceLock::new();
    let re_meta = RE_META.get_or_init(|| Regex::new(r"(?is)<meta\b([^>]+)/?>").unwrap());

    let mut cover_id: Option<String> = None;
    for cap in re_meta.captures_iter(opf_xml) {
        let attrs = &cap[1];
        if extract_attr(attrs, "name").as_deref() == Some("cover") {
            cover_id = extract_attr(attrs, "content");
            break;
        }
    }

    let mut fallback_href: Option<String> = None;
    for cap in re_manifest_item().captures_iter(opf_xml) {
        let attrs = &cap[1];
        let media_type = extract_attr(attrs, "media-type").unwrap_or_default();
        if !media_type.starts_with("image/") {
            continue;
        }
        let href = match extract_attr(attrs, "href") {
            Some(h) => h,
            None => continue,
        };
        let props = extract_attr(attrs, "properties").unwrap_or_default();
        let id = extract_attr(attrs, "id").unwrap_or_default();

        if props.contains("cover-image") {
            return Some(href);
        }
        if cover_id.as_deref() == Some(id.as_str()) {
            return Some(href);
        }
        if fallback_href.is_none()
            && (id.to_ascii_lowercase().contains("cover")
                || href.to_ascii_lowercase().contains("cover"))
        {
            fallback_href = Some(href);
        }
    }

    fallback_href
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .trim()
        .to_string()
}

fn strip_html_tags(s: &str) -> String {
    static RE_TAGS: OnceLock<Regex> = OnceLock::new();
    let re = RE_TAGS.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    re.replace_all(s, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Fast O(n) single-pass visible text character counter for EPUB XHTML chapters.
/// Ignores `<head>`, `<script>`, `<style>`, comments, and HTML markup tags so cover/title
/// pages weigh near 0 while actual prose chapters carry proportional book progress weight.
fn count_visible_html_chars(raw_html: &str) -> usize {
    let bytes = raw_html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut count = 0usize;
    let mut prev_space = true;
    let mut skip_tag: Option<&'static [u8]> = None;

    while i < len {
        let b = bytes[i];
        if b == b'<' {
            // Skip HTML comments `<!-- ... -->`
            if i + 4 <= len && &bytes[i..i + 4] == b"<!--" {
                i += 4;
                while i + 3 <= len && &bytes[i..i + 3] != b"-->" {
                    i += 1;
                }
                i = (i + 3).min(len);
                continue;
            }
            // Extract tag name (up to whitespace, `>`, or `/`)
            let tag_start = i + 1;
            let mut j = tag_start;
            let is_closing = j < len && bytes[j] == b'/';
            if is_closing {
                j += 1;
            }
            let name_start = j;
            while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b':') {
                j += 1;
            }
            let tag_name = &bytes[name_start..j];

            // Advance to end of tag `>`
            let mut k = j;
            let mut self_closing = false;
            while k < len && bytes[k] != b'>' {
                if bytes[k] == b'/' && k + 1 < len && bytes[k + 1] == b'>' {
                    self_closing = true;
                }
                k += 1;
            }
            i = (k + 1).min(len);

            if let Some(target) = skip_tag {
                if is_closing && tag_name.eq_ignore_ascii_case(target) {
                    skip_tag = None;
                }
            } else if !is_closing && !self_closing {
                if tag_name.eq_ignore_ascii_case(b"head") {
                    skip_tag = Some(b"head");
                } else if tag_name.eq_ignore_ascii_case(b"style") {
                    skip_tag = Some(b"style");
                } else if tag_name.eq_ignore_ascii_case(b"script") {
                    skip_tag = Some(b"script");
                } else if tag_name.eq_ignore_ascii_case(b"title") {
                    skip_tag = Some(b"title");
                }
            }
            if !prev_space {
                prev_space = true;
            }
            continue;
        }

        if skip_tag.is_some() {
            i += 1;
            continue;
        }

        // Collapse HTML entities like `&uuml;` / `&#160;` to 1 character
        if b == b'&' {
            let mut k = i + 1;
            while k < len && k - i <= 10 && bytes[k] != b';' && bytes[k] != b'<' && !bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < len && bytes[k] == b';' {
                let entity = &bytes[i + 1..k];
                if entity.eq_ignore_ascii_case(b"nbsp") || entity == b"#160" {
                    prev_space = true;
                } else {
                    count += 1;
                    prev_space = false;
                }
                i = k + 1;
                continue;
            }
        }

        // Decode UTF-8 char cleanly
        let ch = raw_html[i..].chars().next().unwrap_or(' ');
        let ch_len = ch.len_utf8();
        if ch.is_whitespace() {
            if !prev_space && count > 0 {
                count += 1;
                prev_space = true;
            }
        } else {
            count += 1;
            prev_space = false;
        }
        i += ch_len;
    }

    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;
    use zip::write::SimpleFileOptions;

    fn build_sample_epub() -> NamedTempFile {
        let tmp = NamedTempFile::new().unwrap();
        {
            let mut z = zip::ZipWriter::new(tmp.reopen().unwrap());
            let opts = SimpleFileOptions::default();
            z.start_file("META-INF/container.xml", opts).unwrap();
            z.write_all(
                br#"<?xml version="1.0"?>
                <container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
            )
            .unwrap();

            z.start_file("OEBPS/content.opf", opts).unwrap();
            z.write_all(
                br#"<package>
                  <metadata>
                    <dc:title>American Psycho</dc:title>
                    <dc:creator>Bret Easton Ellis</dc:creator>
                    <dc:date>1991-03-06</dc:date>
                    <meta name="cover" content="cov1"/>
                  </metadata>
                  <manifest>
                    <item id="cov1" href="images/cover.jpg" media-type="image/jpeg"/>
                    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
                    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
                    <item id="ch2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
                  </manifest>
                  <spine toc="ncx">
                    <itemref idref="ch1"/>
                    <itemref idref="ch2"/>
                  </spine>
                </package>"#,
            )
            .unwrap();

            z.start_file("OEBPS/toc.ncx", opts).unwrap();
            z.write_all(
                br#"<ncx><navMap>
                    <navPoint id="n1"><navLabel><text>Kapitel 1: Prolog</text></navLabel><content src="text/ch1.xhtml"/></navPoint>
                    <navPoint id="n2"><navLabel><text>Kapitel 2: Manhattan</text></navLabel><content src="text/ch2.xhtml"/></navPoint>
                </navMap></ncx>"#,
            )
            .unwrap();

            z.start_file("OEBPS/text/ch1.xhtml", opts).unwrap();
            z.write_all(
                br#"<html><head><style>body{color:black}</style></head><body>
                    <h1>Prolog</h1>
                    <script>alert('xss')</script>
                    <p style="color:#000" onclick="evil()">Hallo Welt</p>
                    <img src="../images/cover.jpg" onerror="alert(1)" />
                    <a href="ch2.xhtml">Weiter</a>
                    <a href="javascript:alert(2)">Bad</a>
                </body></html>"#,
            )
            .unwrap();

            z.start_file("OEBPS/text/ch2.xhtml", opts).unwrap();
            z.write_all(b"<html><body><h2>Manhattan</h2><p>Zweites Kapitel.</p></body></html>")
                .unwrap();

            z.start_file("OEBPS/images/cover.jpg", opts).unwrap();
            z.write_all(&[0xFF, 0xD8, 0xFF, 0xE0, 0xAA, 0xFF, 0xD9])
                .unwrap();

            z.start_file("OEBPS/images/bad.svg", opts).unwrap();
            z.write_all(b"<svg onload='alert(1)'></svg>").unwrap();
            z.finish().unwrap();
        }
        tmp
    }

    #[test]
    fn parses_epub_title_author_and_cover() {
        let tmp = build_sample_epub();
        let meta = parse_epub(tmp.path(), true).unwrap();
        assert_eq!(meta.title.as_deref(), Some("American Psycho"));
        assert_eq!(meta.author.as_deref(), Some("Bret Easton Ellis"));
        assert_eq!(meta.year, Some(1991));
        let (ext, bytes) = meta.cover_bytes.unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes[0..2], [0xFF, 0xD8]);
    }

    #[test]
    fn reader_extracts_toc_sanitizes_xss_and_rewrites_assets() {
        let tmp = build_sample_epub();
        let manifest = read_epub_manifest(tmp.path()).unwrap();
        assert_eq!(manifest.chapter_count, 2);
        assert_eq!(manifest.chapters[0].title, "Kapitel 1: Prolog");
        assert_eq!(manifest.chapters[1].title, "Kapitel 2: Manhattan");

        let ch1 = read_epub_chapter(tmp.path(), 0, "file123").unwrap();
        assert!(!ch1.html.contains("<script"), "script tag must be stripped");
        assert!(!ch1.html.contains("onclick"), "inline event handler must be stripped");
        assert!(!ch1.html.contains("onerror"), "onerror handler must be stripped");
        assert!(!ch1.html.contains("javascript:"), "javascript URL must be stripped");
        assert!(!ch1.html.contains("style="), "inline style must be stripped for theme contrast");
        assert!(ch1.html.contains("/api/v1/books/file123/asset/OEBPS/images/cover.jpg"));
        assert!(ch1.html.contains("data-epub-chapter=\"1\""));

        // Safe JPEG asset succeeds; SVG asset is strictly rejected (prevents SVG XSS)
        let (img_bytes, mime) = read_epub_asset(tmp.path(), "OEBPS/images/cover.jpg").unwrap();
        assert_eq!(mime, "image/jpeg");
        assert_eq!(img_bytes[0..2], [0xFF, 0xD8]);
        assert!(read_epub_asset(tmp.path(), "OEBPS/images/bad.svg").is_none());
    }

    #[test]
    fn manifest_weights_cover_and_title_pages_proportionally_for_accurate_progress() {
        let tmp = NamedTempFile::new().unwrap();
        {
            let mut z = zip::ZipWriter::new(tmp.reopen().unwrap());
            let opts = SimpleFileOptions::default();
            z.start_file("META-INF/container.xml", opts).unwrap();
            z.write_all(
                br#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="content.opf"/></rootfiles></container>"#,
            )
            .unwrap();
            z.start_file("content.opf", opts).unwrap();
            z.write_all(
                br#"<package>
                  <metadata><dc:title>Jerry Cotton 0001</dc:title></metadata>
                  <manifest>
                    <item id="c" href="cover.xhtml" media-type="application/xhtml+xml"/>
                    <item id="t" href="title.xhtml" media-type="application/xhtml+xml"/>
                    <item id="m" href="story.xhtml" media-type="application/xhtml+xml"/>
                    <item id="b" href="credits.xhtml" media-type="application/xhtml+xml"/>
                  </manifest>
                  <spine>
                    <itemref idref="c"/>
                    <itemref idref="t"/>
                    <itemref idref="m"/>
                    <itemref idref="b"/>
                  </spine>
                </package>"#,
            )
            .unwrap();
            z.start_file("cover.xhtml", opts).unwrap();
            z.write_all(b"<html><head><title>Cover</title></head><body><img src='cover.jpg'/></body></html>")
                .unwrap();
            z.start_file("title.xhtml", opts).unwrap();
            z.write_all(b"<html><body><h1>Jerry Cotton</h1><p>Band 0001</p></body></html>")
                .unwrap();
            z.start_file("story.xhtml", opts).unwrap();
            let main_prose = format!(
                "<html><head><style>body{{margin:0}}</style></head><body><p>{}</p></body></html>",
                "Es regnete in Strömen über Manhattan. ".repeat(500)
            );
            z.write_all(main_prose.as_bytes()).unwrap();
            z.start_file("credits.xhtml", opts).unwrap();
            z.write_all(b"<html><body><p>Impressum Verlag</p></body></html>")
                .unwrap();
            z.finish().unwrap();
        }

        let manifest = read_epub_manifest(tmp.path()).unwrap();
        assert_eq!(manifest.chapter_count, 4);
        assert_eq!(manifest.chapters[0].text_chars, 0);
        assert!(manifest.chapters[1].text_chars < 50);
        assert!(manifest.chapters[2].text_chars > 15_000);
        assert_eq!(
            manifest.total_text_chars,
            manifest.chapters.iter().map(|c| c.text_chars).sum::<usize>()
        );
        // At start of chapter 3 (index 2, the main story), weighted progress is < 1% (NOT 50%!)
        let before_story = manifest.chapters[0].text_chars + manifest.chapters[1].text_chars;
        let pct_at_story_start = (before_story as f64 / manifest.total_text_chars as f64) * 100.0;
        assert!(
            pct_at_story_start < 1.0,
            "expected < 1% at start of main novel chapter, got {pct_at_story_start:.2}%"
        );
    }
}
