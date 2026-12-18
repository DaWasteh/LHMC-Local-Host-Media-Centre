pub mod audio_tag;
pub mod epub;
pub mod fetcher;
pub mod nfo;
pub mod raw_preview;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use lhmc_db::MediaFileRecord;
use lhmc_parser::{
    is_audio_file, is_book_file, is_photo_raw_file, is_photo_standard_file, is_video_file,
};
use thiserror::Error;
use tracing::debug;

const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(600);
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Simple counting semaphore so burst thumbnail requests from a browser grid
/// never thrash a spinning HDD with 40 simultaneous decodes/FFmpeg spawns!
#[derive(Debug, Clone)]
struct ThumbSemaphore {
    state: Arc<(Mutex<usize>, Condvar)>,
    max_permits: usize,
}

impl ThumbSemaphore {
    fn new(max_permits: usize) -> Self {
        Self {
            state: Arc::new((Mutex::new(0), Condvar::new())),
            max_permits,
        }
    }

    fn acquire(&self) -> ThumbPermit {
        let (lock, cvar) = &*self.state;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        while *active >= self.max_permits {
            active = cvar.wait(active).unwrap_or_else(|e| e.into_inner());
        }
        *active += 1;
        ThumbPermit {
            state: Arc::clone(&self.state),
        }
    }
}

struct ThumbPermit {
    state: Arc<(Mutex<usize>, Condvar)>,
}

impl Drop for ThumbPermit {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        cvar.notify_one();
    }
}

/// Per-drive semaphore map (max 2 concurrent heavy reads per drive letter D:/E:/F:/G:)
/// so independent HDDs run concurrently while no single platter gets seek-thrashed!
#[derive(Debug, Clone)]
struct PerDriveSemaphores {
    per_drive_permits: usize,
    map: Arc<Mutex<HashMap<String, ThumbSemaphore>>>,
}

impl PerDriveSemaphores {
    fn new(per_drive_permits: usize) -> Self {
        Self {
            per_drive_permits,
            map: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn acquire_for_path(&self, path: &Path) -> ThumbPermit {
        let key = drive_key_for_path(path);
        let sem = {
            let mut guard = self.map.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .entry(key)
                .or_insert_with(|| ThumbSemaphore::new(self.per_drive_permits))
                .clone()
        };
        sem.acquire()
    }
}

fn drive_key_for_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return format!("{}:", (bytes[0] as char).to_ascii_uppercase());
    }
    "default".into()
}

/// Single-flight deduplicator: prevents 12 concurrent browser requests for the same uncached
/// thumbnail from triggering 12 parallel decodes or FFmpeg runs.
#[derive(Debug, Clone, Default)]
struct SingleFlight {
    locks: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl SingleFlight {
    fn lock_for(&self, key: &str) -> Arc<Mutex<()>> {
        let mut guard = self.locks.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() > 2048 {
            guard.retain(|_, v| Arc::strong_count(v) > 1);
        }
        guard
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }
}

/// Negative cache for files known to lack embedded artwork/covers (10 min TTL),
/// eliminating repeated FFmpeg spawns on audio tracks without covers.
#[derive(Debug, Clone, Default)]
struct NegativeCache {
    misses: Arc<Mutex<HashMap<String, Instant>>>,
}

impl NegativeCache {
    fn is_recent_miss(&self, key: &str) -> bool {
        let now = Instant::now();
        let mut guard = self.misses.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&exp) = guard.get(key) {
            if exp > now {
                return true;
            }
            guard.remove(key);
        }
        false
    }

    fn record_miss(&self, key: &str) {
        let mut guard = self.misses.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() > 4096 {
            let now = Instant::now();
            guard.retain(|_, exp| *exp > now);
        }
        guard.insert(key.to_string(), Instant::now() + NEGATIVE_CACHE_TTL);
    }
}

#[derive(Debug, Error)]
pub enum MetadataError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("preview unavailable for file")]
    PreviewUnavailable,
}

#[derive(Debug, Clone)]
pub struct ResolvedPreview {
    pub path: PathBuf,
    pub content_type: &'static str,
    pub source: &'static str,
}

/// Quantizes requested image width into 3 strict SSD cache buckets to prevent cache-busting DoS:
/// - `360`: Cards, grid posters, Canon R5 gallery tiles (~20–35 KB JPEG!)
/// - `800`: Detail modals, medium previews (~60–110 KB JPEG)
/// - `1600`: Photo Lightbox & 10-foot Smart-TV backdrops (~150–250 KB JPEG)
pub fn quantize_thumb_width(requested: Option<u32>) -> Option<u32> {
    let w = requested?;
    if w == 0 {
        return None;
    }
    if w <= 480 {
        Some(360)
    } else if w <= 1000 {
        Some(800)
    } else {
        Some(1600)
    }
}

/// Manages the fast local SSD cache for 2-tier resized thumbnails (`360`/`800`/`1600`), extracted
/// Canon/RAW previews, EPUB covers, and audio album art — keeping spinning HDDs quiet!
#[derive(Debug, Clone)]
pub struct MediaCacheManager {
    cache_root: PathBuf,
    drive_sems: PerDriveSemaphores,
    single_flight: SingleFlight,
    neg_cache: NegativeCache,
}

impl MediaCacheManager {
    pub fn new(cache_root: impl AsRef<Path>) -> Self {
        let root = cache_root.as_ref().to_path_buf();
        let _ = std::fs::create_dir_all(root.join("previews"));
        let _ = std::fs::create_dir_all(root.join("covers"));
        let _ = std::fs::create_dir_all(root.join("thumbs"));
        let _ = std::fs::create_dir_all(root.join("posters"));
        for bucket in [360u32, 800, 1600] {
            let _ = std::fs::create_dir_all(root.join("resized").join(bucket.to_string()));
        }
        Self {
            cache_root: root,
            // Max 2 concurrent heavy ops per physical drive letter (D:/E:/F:/G:)
            drive_sems: PerDriveSemaphores::new(2),
            single_flight: SingleFlight::default(),
            neg_cache: NegativeCache::default(),
        }
    }

    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// Resolves a media item's poster/backdrop/logo artwork path with:
    /// - Automatic SSD thumbnail resizing when `?w=360|800|1600` is requested (0 HDD I/O on cache hit!)
    /// - Automatic TIFF/HEIF/BMP safety conversion (never serves 300 MB–2.9 GB `.tif` files to `<img>`!)
    /// - Transparent logo preservation (`preserve_alpha = true`).
    pub fn resolve_artwork_file(
        &self,
        source_path: &Path,
        cache_key: &str,
        requested_width: Option<u32>,
        preserve_alpha: bool,
    ) -> Result<ResolvedPreview, MetadataError> {
        if !source_path.exists() {
            return Err(MetadataError::PreviewUnavailable);
        }
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("jpg")
            .to_ascii_lowercase();

        if preserve_alpha {
            return Ok(ResolvedPreview {
                path: source_path.to_path_buf(),
                content_type: image_mime(&ext),
                source: "direct_logo",
            });
        }

        let is_browser_unsafe = matches!(
            ext.as_str(),
            "tif" | "tiff" | "heic" | "heif" | "hif" | "jxl" | "bmp"
        );
        let bucket = quantize_thumb_width(requested_width)
            .or(if is_browser_unsafe { Some(1600) } else { None });

        if let Some(target_w) = bucket {
            return self.resolve_resized_image(source_path, cache_key, target_w);
        }

        Ok(ResolvedPreview {
            path: source_path.to_path_buf(),
            content_type: image_mime(&ext),
            source: "direct_artwork",
        })
    }

    /// Generates (or serves directly from SSD cache) a compact JPEG thumbnail resized to `bucket_width`
    /// (`360`, `800`, or `1600`). Uses pure-Rust `image` crate for JPEG/PNG/WebP/GIF (~15–40 ms) and
    /// throttled FFmpeg for `.tif`/`.tiff`/HEIF/RAW, with single-flight deduplication and per-drive throttling.
    pub fn resolve_resized_image(
        &self,
        source_path: &Path,
        cache_key: &str,
        bucket_width: u32,
    ) -> Result<ResolvedPreview, MetadataError> {
        let safe_key = sanitize_cache_key(cache_key);
        let cached = self
            .cache_root
            .join("resized")
            .join(bucket_width.to_string())
            .join(format!("{safe_key}.jpg"));

        if cached.exists() {
            return Ok(ResolvedPreview {
                path: cached,
                content_type: "image/jpeg",
                source: "ssd_resized_cache",
            });
        }

        let flight_key = format!("resize:{bucket_width}:{safe_key}");
        let key_lock = self.single_flight.lock_for(&flight_key);
        let _flight_guard = key_lock.lock().unwrap_or_else(|e| e.into_inner());

        if cached.exists() {
            return Ok(ResolvedPreview {
                path: cached,
                content_type: "image/jpeg",
                source: "ssd_resized_cache",
            });
        }

        if !source_path.exists() {
            return Err(MetadataError::PreviewUnavailable);
        }

        let _drive_permit = self.drive_sems.acquire_for_path(source_path);
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let quality = match bucket_width {
            0..=480 => 82,
            481..=1000 => 85,
            _ => 88,
        };

        // Fast pure-Rust decode+resize for standard web formats (no process spawn!)
        if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif")
            && rust_resize_to_jpeg(source_path, &cached, bucket_width, quality)
        {
            return Ok(ResolvedPreview {
                path: cached,
                content_type: "image/jpeg",
                source: "ssd_resized_rust",
            });
        }

        // Throttled FFmpeg fallback for TIFF (300 MB–2.9 GB!), HEIF/HIF, BMP, JXL, or exotic JPEGs
        if ffmpeg_resize_to_jpeg(source_path, &cached, bucket_width) {
            return Ok(ResolvedPreview {
                path: cached,
                content_type: "image/jpeg",
                source: "ssd_resized_ffmpeg",
            });
        }

        // Last resort for browser-safe files: serve original if resize somehow failed
        if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif") {
            return Ok(ResolvedPreview {
                path: source_path.to_path_buf(),
                content_type: image_mime(&ext),
                source: "direct_fallback",
            });
        }

        Err(MetadataError::PreviewUnavailable)
    }

    /// Resolves (or lazily generates & caches on SSD) the fastest visual preview for ANY media file,
    /// optionally serving a tiny SSD-cached `?w=360|800|1600` thumbnail (critical for 8–20 MB Canon R5 photos!).
    pub fn resolve_file_preview(
        &self,
        file: &MediaFileRecord,
        requested_width: Option<u32>,
    ) -> Result<ResolvedPreview, MetadataError> {
        let safe_key = sanitize_cache_key(&file.content_hash);
        let bucket = quantize_thumb_width(requested_width);

        // Instant 0-HDD-I/O fast path if the requested resized bucket is already cached on SSD!
        if let Some(target_w) = bucket {
            let resized_key = format!("fp_{safe_key}");
            let cached_resized = self
                .cache_root
                .join("resized")
                .join(target_w.to_string())
                .join(format!("{resized_key}.jpg"));
            if cached_resized.exists() {
                return Ok(ResolvedPreview {
                    path: cached_resized,
                    content_type: "image/jpeg",
                    source: "ssd_resized_cache",
                });
            }
        }

        let base = self.resolve_file_preview_base(file, &safe_key)?;
        if let Some(target_w) = bucket {
            let resized_key = format!("fp_{safe_key}");
            if let Ok(resized) = self.resolve_resized_image(&base.path, &resized_key, target_w) {
                return Ok(resized);
            }
        }
        Ok(base)
    }

    fn resolve_file_preview_base(
        &self,
        file: &MediaFileRecord,
        safe_key: &str,
    ) -> Result<ResolvedPreview, MetadataError> {
        // 1. Companion JPEG/HIF preview paired with a RAW file (never duplicated in gallery!)
        if let Some(ref companion) = file.companion_preview_path {
            let comp_path = PathBuf::from(companion);
            if comp_path.exists() {
                let ext = comp_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("jpg")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") {
                    return Ok(ResolvedPreview {
                        path: comp_path,
                        content_type: image_mime(&ext),
                        source: "companion_jpeg",
                    });
                }
                // Companion is HEIF/HIF (e.g. Canon R5 10-bit HDR PQ `.HIF`) -> transcode once to cached JPEG
                let cached = self.cache_root.join("previews").join(format!("{safe_key}.jpg"));
                if cached.exists() {
                    return Ok(ResolvedPreview {
                        path: cached,
                        content_type: "image/jpeg",
                        source: "ssd_cache",
                    });
                }
                let _permit = self.drive_sems.acquire_for_path(&comp_path);
                if ffmpeg_resize_to_jpeg(&comp_path, &cached, 1920) {
                    return Ok(ResolvedPreview {
                        path: cached,
                        content_type: "image/jpeg",
                        source: "companion_converted",
                    });
                }
            }
        }

        let cached_preview = self.cache_root.join("previews").join(format!("{safe_key}.jpg"));
        if cached_preview.exists() {
            return Ok(ResolvedPreview {
                path: cached_preview,
                content_type: "image/jpeg",
                source: "ssd_cache",
            });
        }

        let src_path = PathBuf::from(&file.absolute_path);
        if !src_path.exists() {
            return Err(MetadataError::PreviewUnavailable);
        }

        // 2. Standalone Camera RAW (Canon R5 `.CR3`, `.CR2`, `.NEF`, `.ARW`, `.DNG`, ...)
        if file.media_role == "raw_master" || is_photo_raw_file(&src_path) {
            let key_lock = self.single_flight.lock_for(&format!("raw:{safe_key}"));
            let _fg = key_lock.lock().unwrap_or_else(|e| e.into_inner());
            if cached_preview.exists() {
                return Ok(ResolvedPreview {
                    path: cached_preview,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }
            let _permit = self.drive_sems.acquire_for_path(&src_path);
            if let Some(jpeg_bytes) = raw_preview::extract_embedded_jpeg(&src_path) {
                atomic_write_bytes(&cached_preview, &jpeg_bytes)?;
                debug!(file = %src_path.display(), "Extracted and cached embedded RAW JPEG preview");
                return Ok(ResolvedPreview {
                    path: cached_preview,
                    content_type: "image/jpeg",
                    source: "raw_embedded_preview",
                });
            }
            if ffmpeg_resize_to_jpeg(&src_path, &cached_preview, 1920) {
                return Ok(ResolvedPreview {
                    path: cached_preview,
                    content_type: "image/jpeg",
                    source: "raw_ffmpeg_fallback",
                });
            }
            return Err(MetadataError::PreviewUnavailable);
        }

        // 3. Standard raster photo
        if is_photo_standard_file(&src_path) {
            let ext = file.extension.to_ascii_lowercase();
            if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif") {
                return Ok(ResolvedPreview {
                    path: src_path,
                    content_type: image_mime(&ext),
                    source: "direct_image",
                });
            }
            // Legacy/exotic raster (TIFF, BMP, HEIC, HIF, JXL) -> convert once to cached JPEG
            let key_lock = self.single_flight.lock_for(&format!("img:{safe_key}"));
            let _fg = key_lock.lock().unwrap_or_else(|e| e.into_inner());
            if cached_preview.exists() {
                return Ok(ResolvedPreview {
                    path: cached_preview,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }
            let _permit = self.drive_sems.acquire_for_path(&src_path);
            if ffmpeg_resize_to_jpeg(&src_path, &cached_preview, 1920) {
                return Ok(ResolvedPreview {
                    path: cached_preview,
                    content_type: "image/jpeg",
                    source: "image_converted",
                });
            }
        }

        // 4. E-Book (`.epub`) cover extraction
        if is_book_file(&src_path) && file.extension.eq_ignore_ascii_case("epub") {
            let cover_jpg = self.cache_root.join("covers").join(format!("{safe_key}.jpg"));
            let cover_png = self.cache_root.join("covers").join(format!("{safe_key}.png"));
            if cover_jpg.exists() {
                return Ok(ResolvedPreview {
                    path: cover_jpg,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }
            if cover_png.exists() {
                return Ok(ResolvedPreview {
                    path: cover_png,
                    content_type: "image/png",
                    source: "ssd_cache",
                });
            }
            let neg_key = format!("epub:{safe_key}");
            if self.neg_cache.is_recent_miss(&neg_key) {
                return Err(MetadataError::PreviewUnavailable);
            }
            let key_lock = self.single_flight.lock_for(&neg_key);
            let _fg = key_lock.lock().unwrap_or_else(|e| e.into_inner());
            if cover_jpg.exists() {
                return Ok(ResolvedPreview {
                    path: cover_jpg,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }
            let _permit = self.drive_sems.acquire_for_path(&src_path);
            if let Some(meta) = epub::parse_epub(&src_path, true) {
                if let Some((ext, bytes)) = meta.cover_bytes {
                    let norm_ext = if ext == "png" { "png" } else { "jpg" };
                    let target = self
                        .cache_root
                        .join("covers")
                        .join(format!("{safe_key}.{norm_ext}"));
                    atomic_write_bytes(&target, &bytes)?;
                    return Ok(ResolvedPreview {
                        path: target,
                        content_type: image_mime(norm_ext),
                        source: "epub_cover",
                    });
                }
            }
            self.neg_cache.record_miss(&neg_key);
            return Err(MetadataError::PreviewUnavailable);
        }

        // 5. Audio embedded cover art (pure-Rust lofty < 1ms first, ffmpeg fallback + negative cache!)
        if is_audio_file(&src_path) {
            let target_jpg = self.cache_root.join("covers").join(format!("{safe_key}.jpg"));
            let target_png = self.cache_root.join("covers").join(format!("{safe_key}.png"));
            if target_jpg.exists() {
                return Ok(ResolvedPreview {
                    path: target_jpg,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }
            if target_png.exists() {
                return Ok(ResolvedPreview {
                    path: target_png,
                    content_type: "image/png",
                    source: "ssd_cache",
                });
            }
            let neg_key = format!("audio:{safe_key}");
            if self.neg_cache.is_recent_miss(&neg_key) {
                return Err(MetadataError::PreviewUnavailable);
            }
            let key_lock = self.single_flight.lock_for(&neg_key);
            let _fg = key_lock.lock().unwrap_or_else(|e| e.into_inner());
            if target_jpg.exists() {
                return Ok(ResolvedPreview {
                    path: target_jpg,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }
            let _permit = self.drive_sems.acquire_for_path(&src_path);
            if let Some(tags) = audio_tag::read_audio_tags(&src_path, true) {
                if let Some((ext, bytes)) = tags.cover {
                    let norm_ext = if ext == "png" { "png" } else { "jpg" };
                    let dst = if norm_ext == "png" {
                        target_png.clone()
                    } else {
                        target_jpg.clone()
                    };
                    if atomic_write_bytes(&dst, &bytes).is_ok() {
                        return Ok(ResolvedPreview {
                            path: dst,
                            content_type: image_mime(norm_ext),
                            source: "audio_lofty_cover",
                        });
                    }
                }
            }
            if ffmpeg_extract_audio_cover(&src_path, &target_jpg) {
                return Ok(ResolvedPreview {
                    path: target_jpg,
                    content_type: "image/jpeg",
                    source: "audio_embedded_cover",
                });
            }
            self.neg_cache.record_miss(&neg_key);
            return Err(MetadataError::PreviewUnavailable);
        }

        // 6. Video smart keyframe thumbnail (per-drive throttled + single-flight + skips dark intro fades!)
        if is_video_file(&src_path) {
            let target = self.cache_root.join("thumbs").join(format!("{safe_key}.jpg"));
            let has_good_cached = target.metadata().map(|m| m.len() >= 6_000).unwrap_or(false);
            if has_good_cached {
                return Ok(ResolvedPreview {
                    path: target,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }

            let neg_key = format!("vid:{safe_key}");
            if self.neg_cache.is_recent_miss(&neg_key) {
                return Err(MetadataError::PreviewUnavailable);
            }
            let key_lock = self.single_flight.lock_for(&neg_key);
            let _fg = key_lock.lock().unwrap_or_else(|e| e.into_inner());
            if target.metadata().map(|m| m.len() >= 6_000).unwrap_or(false) {
                return Ok(ResolvedPreview {
                    path: target,
                    content_type: "image/jpeg",
                    source: "ssd_cache",
                });
            }

            let _permit = self.drive_sems.acquire_for_path(&src_path);
            let candidate_seeks: Vec<f64> = if let Some(dur_ms) = file.duration_ms {
                let dur_s = (dur_ms as f64) / 1000.0;
                vec![
                    (dur_s * 0.22).clamp(10.0, 420.0),
                    (dur_s * 0.45).clamp(5.0, 900.0),
                    (dur_s * 0.08).clamp(1.0, 30.0),
                ]
            } else {
                vec![240.0, 90.0, 30.0, 5.0]
            };

            let mut best_ok = false;
            for ss in candidate_seeks {
                if ffmpeg_extract_video_thumb(&src_path, &target, ss) {
                    best_ok = true;
                    if target.metadata().map(|m| m.len() >= 6_000).unwrap_or(false) {
                        break;
                    }
                }
            }
            if best_ok && target.exists() {
                return Ok(ResolvedPreview {
                    path: target,
                    content_type: "image/jpeg",
                    source: "video_frame_thumb",
                });
            }
            self.neg_cache.record_miss(&neg_key);
        }

        Err(MetadataError::PreviewUnavailable)
    }
}

fn sanitize_cache_key(content_hash: &str) -> String {
    content_hash
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn unique_tmp_path(dst: &Path, ext: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let stem = dst
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("lhmc");
    dst.with_file_name(format!("{stem}.{pid}.{seq}.tmp.{ext}"))
}

fn atomic_write_bytes(dst: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = unique_tmp_path(dst, "bin");
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, dst) {
        let _ = std::fs::remove_file(&tmp);
        // Windows rename fails if dst already raced into existence
        if dst.exists() {
            return Ok(());
        }
        return Err(e);
    }
    Ok(())
}

pub fn image_mime(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        _ => "image/jpeg",
    }
}

fn rust_resize_to_jpeg(src: &Path, dst: &Path, max_width: u32, quality: u8) -> bool {
    use image::ImageDecoder;

    let Ok(reader) = image::ImageReader::open(src) else {
        return false;
    };
    let Ok(reader) = reader.with_guessed_format() else {
        return false;
    };
    let Ok(mut decoder) = reader.into_decoder() else {
        return false;
    };
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let Ok(mut img) = image::DynamicImage::from_decoder(decoder) else {
        return false;
    };
    img.apply_orientation(orientation);
    let resized = if img.width() > max_width {
        img.resize(max_width, max_width * 4, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut out = Vec::with_capacity(32 * 1024);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    if encoder.encode_image(&rgb).is_err() {
        return false;
    }
    atomic_write_bytes(dst, &out).is_ok() && dst.exists()
}

fn ffmpeg_resize_to_jpeg(src: &Path, dst: &Path, max_width: u32) -> bool {
    let tmp = unique_tmp_path(dst, "jpg");
    let scale = format!("scale='min({max_width},iw)':-2");
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd
        .args(["-y", "-v", "error", "-i"])
        .arg(src)
        .args(["-frames:v", "1", "-vf", &scale, "-q:v", "3"])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.map(|s| s.success()).unwrap_or(false) && tmp.exists() {
        let _ = std::fs::rename(&tmp, dst);
        return dst.exists();
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

fn ffmpeg_extract_audio_cover(src: &Path, dst: &Path) -> bool {
    let tmp = unique_tmp_path(dst, "jpg");
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd
        .args(["-y", "-v", "error", "-i"])
        .arg(src)
        .args(["-an", "-vcodec", "mjpeg", "-frames:v", "1", "-q:v", "3"])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.map(|s| s.success()).unwrap_or(false) && tmp.exists() {
        let _ = std::fs::rename(&tmp, dst);
        return dst.exists();
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

fn ffmpeg_extract_video_thumb(src: &Path, dst: &Path, seek_secs: f64) -> bool {
    let ss = format!("{seek_secs:.2}");
    let tmp = unique_tmp_path(dst, "jpg");
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd
        .args([
            "-y",
            "-v",
            "error",
            "-probesize",
            "4M",
            "-analyzeduration",
            "3M",
            "-ss",
            &ss,
            "-i",
        ])
        .arg(src)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "thumbnail=12,scale=640:-2",
            "-q:v",
            "3",
        ])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if status.map(|s| s.success()).unwrap_or(false) && tmp.exists() {
        let _ = std::fs::rename(&tmp, dst);
        return dst.exists();
    }
    let _ = std::fs::remove_file(&tmp);
    false
}
