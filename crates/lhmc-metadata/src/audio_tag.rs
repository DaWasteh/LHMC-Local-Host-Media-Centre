use std::path::Path;

use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};
use tracing::debug;

#[derive(Debug, Clone, Default)]
pub struct AudioTagInfo {
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub title: Option<String>,
    pub genre: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub year: Option<u32>,
    pub has_cover: bool,
    pub cover: Option<(String, Vec<u8>)>, // (extension, bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbedOutcome {
    Embedded,
    SkippedAlreadyHasCover,
    UnsupportedFormat,
}

/// Pure-Rust, zero-subprocess audio tag & embedded cover reader via `lofty`.
/// Reads MP3 (ID3v2/v1), FLAC, M4A/M4B/AAC (MP4), OGG/Opus, WAV, AIFF, APE in < 1 ms.
pub fn read_audio_tags(path: &Path, extract_cover: bool) -> Option<AudioTagInfo> {
    let tagged = Probe::open(path).ok()?.guess_file_type().ok()?.read().ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;

    let artist = tag.artist().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let album_artist = tag
        .get_string(ItemKey::AlbumArtist)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let album = tag.album().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let title = tag.title().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let genre = tag
        .genre()
        .map(|s| clean_id3_genre(s.trim()))
        .filter(|s| !s.is_empty());
    let track_number = tag.track().filter(|&n| n > 0 && n < 10_000);
    let disc_number = tag.disk().filter(|&n| n > 0 && n < 1000);
    let year = tag.date().map(|d| d.year as u32).filter(|y| (1900..=2100).contains(y));

    let pictures = tag.pictures();
    let best_pic = pictures
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront && !p.data().is_empty())
        .or_else(|| pictures.iter().find(|p| !p.data().is_empty()));

    let has_cover = best_pic.is_some();
    let cover = if extract_cover {
        best_pic.map(|p| {
            let ext = match p.mime_type() {
                Some(MimeType::Png) => "png",
                Some(MimeType::Gif) => "gif",
                _ => detect_image_ext(p.data()).unwrap_or("jpg"),
            };
            (ext.to_string(), p.data().to_vec())
        })
    } else {
        None
    };

    Some(AudioTagInfo {
        artist,
        album_artist,
        album,
        title,
        genre,
        track_number,
        disc_number,
        year,
        has_cover,
        cover,
    })
}

fn clean_id3_genre(raw: &str) -> String {
    // Strip legacy ID3v1 numeric prefix like "(17)Rock" -> "Rock"
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix('(') {
        if let Some((num, tail)) = rest.split_once(')') {
            if num.chars().all(|c| c.is_ascii_digit()) && !tail.trim().is_empty() {
                return tail.trim().to_string();
            }
        }
    }
    s.to_string()
}

/// Returns true if the audio file format supports safe lossless in-place tag cover embedding.
pub fn supports_cover_embedding(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "m4a" | "m4b" | "aac" | "ogg" | "opus" | "wav" | "aiff" | "aif" | "wv" | "ape"
    )
}

/// Losslessly embeds front cover art directly into MP3 (ID3v2.3 — universal compatibility with
/// Mp3tag, Windows Explorer, Android, iOS & car stereos), FLAC, M4A/M4B, OGG/Opus, WAV, or AIFF
/// without re-encoding a single audio sample.
pub fn embed_cover_into_audio_file(
    path: &Path,
    image_bytes: &[u8],
    force_overwrite: bool,
) -> Result<EmbedOutcome, String> {
    if !supports_cover_embedding(path) {
        return Ok(EmbedOutcome::UnsupportedFormat);
    }
    if image_bytes.len() < 512 {
        return Err("cover image too small / invalid".into());
    }

    let mime = match detect_image_ext(image_bytes) {
        Some("png") => MimeType::Png,
        Some("jpg") => MimeType::Jpeg,
        _ => return Err("cover image must be valid JPEG or PNG".into()),
    };

    let mut tagged = Probe::open(path)
        .map_err(|e| format!("open failed: {e}"))?
        .guess_file_type()
        .map_err(|e| format!("guess_file_type failed: {e}"))?
        .read()
        .map_err(|e| format!("tag read failed: {e}"))?;

    if !force_overwrite {
        let already_has = tagged
            .tags()
            .iter()
            .any(|t| t.pictures().iter().any(|p| p.data().len() >= 512));
        if already_has {
            return Ok(EmbedOutcome::SkippedAlreadyHasCover);
        }
    }

    if tagged.primary_tag_mut().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }

    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| "could not create primary audio tag".to_string())?;

    tag.remove_picture_type(PictureType::CoverFront);
    let pic = Picture::unchecked(image_bytes.to_vec())
        .pic_type(PictureType::CoverFront)
        .mime_type(mime)
        .build();
    tag.push_picture(pic);

    // Use ID3v2.3 for MP3 so Mp3tag, Windows Explorer, VLC, iOS, Android, and car stereos all read it!
    let opts = WriteOptions::new().use_id3v23(true);
    tagged
        .save_to_path(path, opts)
        .map_err(|e| format!("save_to_path failed: {e}"))?;

    debug!(file = %path.display(), bytes = image_bytes.len(), "Embedded CoverFront into audio tags");
    Ok(EmbedOutcome::Embedded)
}

pub fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        Some("jpg")
    } else if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        Some("png")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::Builder;

    /// Minimal valid MPEG-1 Layer III (128kbps, 44.1kHz, 417-byte) silent frame so lofty
    /// recognizes the temp file as a genuine `.mp3` without external fixtures.
    fn minimal_mp3_bytes() -> Vec<u8> {
        let mut frame = vec![0u8; 417];
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x90;
        frame[3] = 0x00;
        let mut out = Vec::new();
        for _ in 0..4 {
            out.extend_from_slice(&frame);
        }
        out
    }

    fn minimal_jpeg_bytes() -> Vec<u8> {
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpg.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        jpg.resize(1024, 0xAA);
        jpg.push(0xFF);
        jpg.push(0xD9);
        jpg
    }

    #[test]
    fn embeds_and_reads_back_id3v23_cover_in_mp3() {
        let mut tmp = Builder::new().suffix(".mp3").tempfile().unwrap();
        tmp.write_all(&minimal_mp3_bytes()).unwrap();
        tmp.flush().unwrap();

        let cover = minimal_jpeg_bytes();
        let outcome = embed_cover_into_audio_file(tmp.path(), &cover, false).unwrap();
        assert_eq!(outcome, EmbedOutcome::Embedded);

        // Second call without force must skip cleanly
        let skipped = embed_cover_into_audio_file(tmp.path(), &cover, false).unwrap();
        assert_eq!(skipped, EmbedOutcome::SkippedAlreadyHasCover);

        // Read back embedded picture via lofty
        let info = read_audio_tags(tmp.path(), true).unwrap();
        assert!(info.has_cover);
        let (ext, bytes) = info.cover.unwrap();
        assert_eq!(ext, "jpg");
        assert_eq!(bytes, cover);
    }
}
