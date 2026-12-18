pub mod analysis;
pub mod hls;
pub mod hw;
pub mod negotiator;
pub mod streaming;
pub mod subtitles;

pub use analysis::{
    detect_end_credits_blackdetect, detect_intro_outro_by_audio, detect_segments_from_chapters,
    detect_video_crop,
};
pub use hls::{ActiveHlsSessionInfo, TranscodeError, TranscodeManager};
pub use hw::HardwareCapabilities;
pub use negotiator::{
    negotiate_playback, parse_stream_tracks, ClientCapabilities, MediaStreamTrack,
    PlaybackDecision, PlaybackMode, SubtitleDeliveryMode,
};
pub use streaming::{mime_for_path, stream_file_with_options, stream_file_with_range};
pub use subtitles::{extract_embedded_subtitle, extract_mkv_fonts, srt_to_webvtt};
