use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use thiserror::Error;

/// Sample window size (64 KiB) read from head, middle, and tail of large files.
pub const SAMPLE_WINDOW_BYTES: u64 = 64 * 1024;
const HASH_PREFIX_V1: &str = "v1:";
const HASH_PREFIX_HEAD_V1: &str = "v1h:";

#[derive(Debug, Error)]
pub enum HashError {
    #[error("failed to open media file for hashing: {0}")]
    Io(#[from] std::io::Error),
}

/// Computes a fast, deterministic content fingerprint for video/audio/ebook media files.
///
/// Format: `v1:<64-char-blake3-hex>`
///
/// Algorithm:
/// - Always feeds `file_size.to_le_bytes()` first so files with identical sampled bytes
///   but different lengths never collide.
/// - If `file_size <= 3 * SAMPLE_WINDOW_BYTES` (192 KiB), hashes the entire file.
/// - Otherwise reads 64 KiB from head (`0`), middle (`(size - 64 KiB) / 2`), and tail (`size - 64 KiB`).
pub fn compute_quick_hash(path: impl AsRef<Path>) -> Result<String, HashError> {
    let mut file = File::open(path.as_ref())?;
    let file_size = file.metadata()?.len();

    let mut hasher = blake3::Hasher::new();
    hasher.update(&file_size.to_le_bytes());

    if file_size <= SAMPLE_WINDOW_BYTES * 3 {
        let mut buf = vec![0u8; file_size as usize];
        file.read_exact(&mut buf)?;
        hasher.update(&buf);
    } else {
        let mut buf = vec![0u8; SAMPLE_WINDOW_BYTES as usize];

        // 1. Head sample
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut buf)?;
        hasher.update(&buf);

        // 2. Middle sample
        let mid_offset = (file_size - SAMPLE_WINDOW_BYTES) / 2;
        file.seek(SeekFrom::Start(mid_offset))?;
        file.read_exact(&mut buf)?;
        hasher.update(&buf);

        // 3. Tail sample
        let tail_offset = file_size - SAMPLE_WINDOW_BYTES;
        file.seek(SeekFrom::Start(tail_offset))?;
        file.read_exact(&mut buf)?;
        hasher.update(&buf);
    }

    Ok(format!("{HASH_PREFIX_V1}{}", hasher.finalize().to_hex()))
}

/// Single-seek HDD-friendly fingerprint for large photo/RAW archives (e.g. Canon R5 `.CR3`).
///
/// Format: `v1h:<64-char-blake3-hex>`
///
/// Reads ONLY `[file_size_le || first_64KiB]` in a single sequential I/O operation (zero mid/tail
/// disk seeks!), making indexing of tens of thousands of 50 MB RAW photos on spinning HDDs ~3x faster
/// while still uniquely capturing EXIF/MakerNote timestamps, shutter counts, and header metadata.
pub fn compute_header_hash(path: impl AsRef<Path>) -> Result<String, HashError> {
    let mut file = File::open(path.as_ref())?;
    let file_size = file.metadata()?.len();

    let mut hasher = blake3::Hasher::new();
    hasher.update(&file_size.to_le_bytes());

    let to_read = file_size.min(SAMPLE_WINDOW_BYTES) as usize;
    let mut buf = vec![0u8; to_read];
    file.read_exact(&mut buf)?;
    hasher.update(&buf);

    Ok(format!("{HASH_PREFIX_HEAD_V1}{}", hasher.finalize().to_hex()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn small_files_with_same_content_have_identical_hash() {
        let mut a = NamedTempFile::new().unwrap();
        let mut b = NamedTempFile::new().unwrap();
        a.write_all(b"LHMC test payload 12345").unwrap();
        b.write_all(b"LHMC test payload 12345").unwrap();

        let ha = compute_quick_hash(a.path()).unwrap();
        let hb = compute_quick_hash(b.path()).unwrap();
        assert_eq!(ha, hb);
        assert!(ha.starts_with("v1:"));
        assert_eq!(ha.len(), 3 + 64);
    }

    #[test]
    fn empty_file_hashes_cleanly() {
        let a = NamedTempFile::new().unwrap();
        let h = compute_quick_hash(a.path()).unwrap();
        assert!(h.starts_with("v1:"));
        let hh = compute_header_hash(a.path()).unwrap();
        assert!(hh.starts_with("v1h:"));
    }

    #[test]
    fn large_file_detects_changes_in_head_middle_and_tail() {
        let size = (SAMPLE_WINDOW_BYTES as usize) * 5; // 320 KiB
        let base = vec![0x42u8; size];

        let write_tmp = |data: &[u8]| {
            let mut f = NamedTempFile::new().unwrap();
            f.write_all(data).unwrap();
            f
        };

        let f_base = write_tmp(&base);
        let h_base = compute_quick_hash(f_base.path()).unwrap();

        let mut mod_head = base.clone();
        mod_head[10] ^= 0xFF;
        assert_ne!(h_base, compute_quick_hash(write_tmp(&mod_head).path()).unwrap());

        let mut mod_mid = base.clone();
        mod_mid[size / 2] ^= 0xFF;
        assert_ne!(h_base, compute_quick_hash(write_tmp(&mod_mid).path()).unwrap());

        let mut mod_tail = base.clone();
        mod_tail[size - 10] ^= 0xFF;
        assert_ne!(h_base, compute_quick_hash(write_tmp(&mod_tail).path()).unwrap());

        let mut extended = base.clone();
        extended.push(0x42);
        assert_ne!(h_base, compute_quick_hash(write_tmp(&extended).path()).unwrap());
    }
}
