use std::path::Path;

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;

/// Streams any local media file over HTTP with full RFC 7233 `Range` support (`206 Partial Content`),
/// accurate MIME types, `X-Content-Type-Options: nosniff`, `Cache-Control`, and `ETag` / `304 Not Modified`!
pub async fn stream_file_with_range(
    path: &Path,
    headers: &HeaderMap,
    content_type_override: Option<&str>,
    etag: Option<&str>,
) -> Response {
    stream_file_with_options(path, headers, content_type_override, etag, None).await
}

pub async fn stream_file_with_options(
    path: &Path,
    headers: &HeaderMap,
    content_type_override: Option<&str>,
    etag: Option<&str>,
    cache_control: Option<&str>,
) -> Response {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(f) => f,
        Err(_) => return (StatusCode::NOT_FOUND, "media file unavailable").into_response(),
    };
    let meta = match file.metadata().await {
        Ok(m) => m,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "stat failed").into_response(),
    };

    let file_size = meta.len();
    let mtime_secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let computed_etag = etag
        .map(|t| format!("\"{t}\""))
        .unwrap_or_else(|| format!("\"{file_size:x}-{mtime_secs:x}\""));

    // Fast 304 Not Modified short-circuit before reading a single byte from SSD/HDD!
    if headers.get(header::RANGE).is_none() {
        if let Some(inm) = headers
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
        {
            if inm.split(',').any(|part| {
                let clean = part.trim().trim_start_matches("W/");
                clean == computed_etag || clean == "*"
            }) {
                let mut builder = Response::builder()
                    .status(StatusCode::NOT_MODIFIED)
                    .header(header::ETAG, &computed_etag)
                    .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
                if let Some(cc) = cache_control {
                    builder = builder.header(header::CACHE_CONTROL, cc);
                }
                return builder
                    .body(Body::empty())
                    .unwrap_or_else(|_| StatusCode::NOT_MODIFIED.into_response());
            }
        }
    }

    let mime = content_type_override.unwrap_or_else(|| mime_for_path(path));

    let range_header = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());

    let (status, start, end) = if let Some(rh) = range_header {
        match parse_single_byte_range(rh, file_size) {
            Some((s, e)) => (StatusCode::PARTIAL_CONTENT, s, e),
            None => {
                let mut resp = (StatusCode::RANGE_NOT_SATISFIABLE, "invalid range").into_response();
                if let Ok(val) = HeaderValue::from_str(&format!("bytes */{file_size}")) {
                    resp.headers_mut().insert(header::CONTENT_RANGE, val);
                }
                return resp;
            }
        }
    } else {
        (StatusCode::OK, 0, file_size.saturating_sub(1))
    };

    if start > 0 && file.seek(SeekFrom::Start(start)).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "seek failed").into_response();
    }

    let length = if file_size == 0 {
        0
    } else {
        end.saturating_sub(start) + 1
    };

    // Use a generous 128 KiB streaming chunk size so spinning HDDs read sequentially with minimal syscalls!
    let limited = file.take(length);
    let stream = ReaderStream::with_capacity(limited, 128 * 1024);
    let body = Body::from_stream(stream);

    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, length.to_string())
        .header(header::ETAG, &computed_etag)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");

    if let Some(cc) = cache_control {
        builder = builder.header(header::CACHE_CONTROL, cc);
    }

    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{file_size}"),
        );
    }

    builder
        .body(body)
        .unwrap_or_else(|_| (StatusCode::INTERNAL_SERVER_ERROR, "stream error").into_response())
}

fn parse_single_byte_range(header_val: &str, file_size: u64) -> Option<(u64, u64)> {
    if file_size == 0 {
        return None;
    }
    let spec = header_val.strip_prefix("bytes=")?.split(',').next()?.trim();
    let (start_s, end_s) = spec.split_once('-')?;

    if start_s.is_empty() {
        // Suffix range: `bytes=-500`
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = file_size.saturating_sub(suffix);
        return Some((start, file_size - 1));
    }

    let start: u64 = start_s.parse().ok()?;
    if start >= file_size {
        return None;
    }

    let end = if end_s.is_empty() {
        file_size - 1
    } else {
        end_s.parse::<u64>().ok()?.min(file_size - 1)
    };

    if start > end {
        return None;
    }
    Some((start, end))
}

pub fn mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        // Video (old to new)
        "mkv" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" | "divx" | "xvid" => "video/x-msvideo",
        "mov" | "qt" => "video/quicktime",
        "wmv" | "asf" => "video/x-ms-wmv",
        "flv" | "f4v" => "video/x-flv",
        "mpg" | "mpeg" | "mpe" | "mpv" | "vob" => "video/mpeg",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "ogv" | "ogm" => "video/ogg",
        "3gp" => "video/3gpp",
        // HLS
        "m3u8" => "application/vnd.apple.mpegurl",
        "m4s" => "video/iso.segment",
        // Audio (old to new)
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "m4b" | "alac" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "wav" => "audio/wav",
        "aiff" | "aif" => "audio/aiff",
        "wma" => "audio/x-ms-wma",
        "wv" => "audio/x-wavpack",
        "ape" => "audio/x-ape",
        "mka" => "audio/x-matroska",
        // Books
        "epub" => "application/epub+zip",
        "pdf" => "application/pdf",
        "cbz" => "application/vnd.comicbook+zip",
        "cbr" => "application/vnd.comicbook-rar",
        "mobi" | "azw" | "azw3" => "application/x-mobipocket-ebook",
        // Photos & RAW
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "heic" | "heif" | "hif" => "image/heif",
        "tif" | "tiff" => "image/tiff",
        "bmp" => "image/bmp",
        "cr3" => "image/x-canon-cr3",
        "cr2" => "image/x-canon-cr2",
        "dng" => "image/x-adobe-dng",
        "nef" => "image/x-nikon-nef",
        "arw" => "image/x-sony-arw",
        // Subtitles & Fonts
        "ass" | "ssa" => "text/x-ssa; charset=utf-8",
        "srt" => "application/x-subrip; charset=utf-8",
        "vtt" => "text/vtt; charset=utf-8",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}
