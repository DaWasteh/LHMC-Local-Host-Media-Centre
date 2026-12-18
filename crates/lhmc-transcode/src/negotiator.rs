use lhmc_db::{ExternalSubtitleRecord, MediaFileRecord, TrackPreferences};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hw::HardwareCapabilities;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientCapabilities {
    #[serde(default = "default_profile")]
    pub profile: String,
    #[serde(default)]
    pub containers: Vec<String>,
    #[serde(default)]
    pub video_codecs: Vec<String>,
    #[serde(default = "default_bit_depth")]
    pub max_video_bit_depth: i64,
    #[serde(default)]
    pub audio_codecs: Vec<String>,
    #[serde(default)]
    pub native_subtitles: Vec<String>,
    #[serde(default)]
    pub supports_jassub: bool,
    #[serde(default = "default_true")]
    pub supports_webvtt: bool,
    pub max_bitrate_bps: Option<i64>,
}

fn default_profile() -> String {
    "web_chrome".into()
}
fn default_bit_depth() -> i64 {
    8
}
fn default_true() -> bool {
    true
}

impl ClientCapabilities {
    pub fn from_preset(preset: &str) -> Self {
        match preset.to_ascii_lowercase().as_str() {
            "native_mpv" | "flutter" | "desktop" | "android" | "android_tv" | "ios_native" => Self {
                profile: "native_mpv".into(),
                containers: vec![
                    "mkv", "mp4", "m4v", "webm", "avi", "mov", "ts", "m2ts", "flv", "wmv", "mpg",
                    "mpeg", "vob", "ogm", "3gp", "rmvb", "mp3", "flac", "opus", "ogg", "m4a",
                    "m4b", "wav", "wma", "ape", "wv", "dsf", "epub", "pdf",
                ]
                .into_iter()
                .map(String::from)
                .collect(),
                video_codecs: vec![
                    "h264", "hevc", "av1", "vp9", "vp8", "mpeg4", "mpeg2video", "mpeg1video",
                    "msmpeg4v3", "wmv3", "vc1", "rv40",
                ]
                .into_iter()
                .map(String::from)
                .collect(),
                max_video_bit_depth: 12,
                audio_codecs: vec![
                    "aac", "ac3", "eac3", "dts", "truehd", "flac", "opus", "vorbis", "mp3",
                    "mp2", "pcm_s16le", "pcm_s24le", "alac", "wmav2", "ape", "wavpack",
                ]
                .into_iter()
                .map(String::from)
                .collect(),
                native_subtitles: vec!["ass", "ssa", "srt", "subrip", "webvtt", "hdmv_pgs_subtitle", "dvd_subtitle"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                supports_jassub: false,
                supports_webvtt: true,
                max_bitrate_bps: None,
            },
            "web_safari" | "ios_safari" | "tvos_web" => Self {
                profile: "web_safari".into(),
                containers: vec!["mp4", "m4v", "mov", "mp3", "m4a", "m4b", "aac", "flac", "wav"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                video_codecs: vec!["h264", "hevc"].into_iter().map(String::from).collect(),
                max_video_bit_depth: 10,
                audio_codecs: vec!["aac", "ac3", "eac3", "mp3", "alac", "flac"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                native_subtitles: vec!["webvtt"].into_iter().map(String::from).collect(),
                supports_jassub: true,
                supports_webvtt: true,
                max_bitrate_bps: None,
            },
            "android_web" | "mobile_chrome" => Self {
                // Mobile Chromium / Android browsers: stick to universally hardware-decoded
                // 8-bit H.264 / VP9 + AAC/Opus/MP3 so phones NEVER stall buffering on 10-bit HEVC or AC3!
                profile: "android_web".into(),
                containers: vec!["mp4", "m4v", "webm", "mp3", "m4a", "ogg", "opus", "wav"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                video_codecs: vec!["h264", "vp9"].into_iter().map(String::from).collect(),
                max_video_bit_depth: 8,
                audio_codecs: vec!["aac", "opus", "vorbis", "mp3"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                native_subtitles: vec!["webvtt"].into_iter().map(String::from).collect(),
                supports_jassub: true,
                supports_webvtt: true,
                max_bitrate_bps: Some(12_000_000),
            },
            "webos_2019" => Self {
                // LG webOS 4.5 (2019): 4K HEVC 10-bit & H.264 & VP9, NO AV1
                profile: "webos_2019".into(),
                containers: vec!["mp4", "m4v", "ts", "mp3", "m4a", "aac", "flac"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                video_codecs: vec!["h264", "hevc", "vp9"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                max_video_bit_depth: 10,
                audio_codecs: vec!["aac", "ac3", "eac3", "mp3"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                native_subtitles: vec!["webvtt"].into_iter().map(String::from).collect(),
                supports_jassub: true,
                supports_webvtt: true,
                max_bitrate_bps: None,
            },
            "webos_2023" => Self {
                // LG webOS 23+ (2023+): 4K HEVC 10-bit + AV1 10-bit + VP9, NO DTS (auto audio-remux to AAC)
                profile: "webos_2023".into(),
                containers: vec!["mp4", "m4v", "webm", "ts", "mp3", "m4a", "aac", "flac"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                video_codecs: vec!["h264", "hevc", "av1", "vp9"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                max_video_bit_depth: 10,
                audio_codecs: vec!["aac", "ac3", "eac3", "mp3", "opus"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                native_subtitles: vec!["webvtt"].into_iter().map(String::from).collect(),
                supports_jassub: true,
                supports_webvtt: true,
                max_bitrate_bps: None,
            },
            "smart_tv" | "webos" | "tizen" => Self {
                profile: "smart_tv".into(),
                containers: vec!["mp4", "m4v", "ts", "mp3", "m4a", "aac", "flac"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                video_codecs: vec!["h264", "hevc", "vp9"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                max_video_bit_depth: 10,
                audio_codecs: vec!["aac", "ac3", "eac3", "mp3"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                native_subtitles: vec!["webvtt"].into_iter().map(String::from).collect(),
                supports_jassub: true,
                supports_webvtt: true,
                max_bitrate_bps: None,
            },
            _ => Self {
                // Default: modern Chromium / Edge / Firefox web client
                profile: "web_chrome".into(),
                containers: vec!["mp4", "m4v", "webm", "mp3", "flac", "ogg", "opus", "m4a", "wav"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                video_codecs: vec!["h264", "vp9", "av1", "hevc"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                max_video_bit_depth: 10,
                audio_codecs: vec!["aac", "opus", "vorbis", "mp3", "flac"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                native_subtitles: vec!["webvtt"].into_iter().map(String::from).collect(),
                supports_jassub: true,
                supports_webvtt: true,
                max_bitrate_bps: None,
            },
        }
    }

    pub fn fill_defaults_from_preset(self) -> Self {
        if self.containers.is_empty() && self.video_codecs.is_empty() && self.audio_codecs.is_empty()
        {
            let mut preset = Self::from_preset(&self.profile);
            if self.max_bitrate_bps.is_some() {
                preset.max_bitrate_bps = self.max_bitrate_bps;
            }
            return preset;
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackMode {
    DirectPlay,
    DirectStreamRemux,
    HardwareTranscode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleDeliveryMode {
    None,
    Native,
    JassubWasm,
    WebVtt,
    BurnIn,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaStreamTrack {
    pub index: i64,
    pub codec_type: String, // "video", "audio", "subtitle", "attachment"
    pub codec_name: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<i64>,
    pub is_default: bool,
    pub is_forced: bool,
    pub filename: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackDecision {
    pub mode: PlaybackMode,
    pub reason: String,
    pub video_copy: bool,
    pub audio_copy: bool,
    pub video_encoder: Option<String>,
    #[serde(default)]
    pub source_video_codec: Option<String>,
    pub selected_audio_index: Option<i64>,
    pub selected_subtitle_index: Option<i64>,
    pub selected_external_subtitle: Option<ExternalSubtitleRecord>,
    pub subtitle_delivery: SubtitleDeliveryMode,
    pub audio_tracks: Vec<MediaStreamTrack>,
    pub subtitle_tracks: Vec<MediaStreamTrack>,
    pub font_attachments: Vec<MediaStreamTrack>,
}

pub fn parse_stream_tracks(streams_json: &str) -> Vec<MediaStreamTrack> {
    let raw: Vec<Value> = serde_json::from_str(streams_json).unwrap_or_default();
    raw.into_iter()
        .filter_map(|v| {
            let index = v.get("index")?.as_i64()?;
            let codec_type = v.get("codec_type")?.as_str()?.to_string();
            let codec_name = v
                .get("codec_name")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_ascii_lowercase();
            let tags = v.get("tags");
            let language = tags
                .and_then(|t| t.get("language").or_else(|| t.get("LANGUAGE")))
                .and_then(Value::as_str)
                .map(|s| s.to_ascii_lowercase());
            let title = tags
                .and_then(|t| t.get("title").or_else(|| t.get("TITLE")))
                .and_then(Value::as_str)
                .map(String::from);
            let filename = tags
                .and_then(|t| t.get("filename").or_else(|| t.get("FILENAME")))
                .and_then(Value::as_str)
                .map(String::from);
            let channels = v.get("channels").and_then(Value::as_i64);
            let disp = v.get("disposition");
            let is_default = disp
                .and_then(|d| d.get("default"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
                == 1;
            let is_forced = disp
                .and_then(|d| d.get("forced"))
                .and_then(Value::as_i64)
                .unwrap_or(0)
                == 1;

            Some(MediaStreamTrack {
                index,
                codec_type,
                codec_name,
                language,
                title,
                channels,
                is_default,
                is_forced,
                filename,
            })
        })
        .collect()
}

/// Core playback negotiation algorithm: **Direct Play First → Direct Stream (Remux) → Hardware-Transcode**.
pub fn negotiate_playback(
    file: &MediaFileRecord,
    caps: &ClientCapabilities,
    hw: &HardwareCapabilities,
    prefs: Option<&TrackPreferences>,
    requested_audio_idx: Option<i64>,
    requested_sub_idx: Option<i64>,
    requested_external_sub_id: Option<&str>,
) -> PlaybackDecision {
    let tracks = parse_stream_tracks(&file.streams_json);
    let audio_tracks: Vec<MediaStreamTrack> = tracks
        .iter()
        .filter(|t| t.codec_type == "audio")
        .cloned()
        .collect();
    let subtitle_tracks: Vec<MediaStreamTrack> = tracks
        .iter()
        .filter(|t| t.codec_type == "subtitle")
        .cloned()
        .collect();
    let font_attachments: Vec<MediaStreamTrack> = tracks
        .iter()
        .filter(|t| t.codec_type == "attachment")
        .cloned()
        .collect();

    // Non-video media (Music, Audiobooks, Books, Photos): Direct Play if container/codec supported,
    // otherwise lightweight audio transcode for legacy formats (WMA/APE/DSF on web browsers).
    if file.video_codec.is_none()
        && !lhmc_parser::is_video_file(std::path::Path::new(&file.file_name))
    {
        let ext = file.extension.to_ascii_lowercase();
        let is_audio = lhmc_parser::is_audio_file(std::path::Path::new(&file.file_name));
        let container_ok = caps.containers.iter().any(|c| c.eq_ignore_ascii_case(&ext));

        if !is_audio || container_ok {
            return PlaybackDecision {
                mode: PlaybackMode::DirectPlay,
                reason: "Direct Play (native asset/audio container)".into(),
                video_copy: true,
                audio_copy: true,
                video_encoder: None,
                source_video_codec: None,
                selected_audio_index: audio_tracks.first().map(|a| a.index),
                selected_subtitle_index: None,
                selected_external_subtitle: None,
                subtitle_delivery: SubtitleDeliveryMode::None,
                audio_tracks,
                subtitle_tracks,
                font_attachments,
            };
        }

        return PlaybackDecision {
            mode: PlaybackMode::DirectStreamRemux,
            reason: format!("Legacy/unsupported audio format '.{ext}' transcoded to AAC-HLS"),
            video_copy: false,
            audio_copy: false,
            video_encoder: None,
            source_video_codec: None,
            selected_audio_index: audio_tracks.first().map(|a| a.index),
            selected_subtitle_index: None,
            selected_external_subtitle: None,
            subtitle_delivery: SubtitleDeliveryMode::None,
            audio_tracks,
            subtitle_tracks,
            font_attachments,
        };
    }

    // 1. Resolve preferred Audio track
    let selected_audio = requested_audio_idx
        .and_then(|idx| audio_tracks.iter().find(|t| t.index == idx))
        .or_else(|| {
            prefs
                .and_then(|p| p.preferred_audio_lang.as_deref())
                .and_then(|lang| {
                    audio_tracks.iter().find(|t| {
                        t.language
                            .as_deref()
                            .map(|l| lang_matches(l, lang))
                            .unwrap_or(false)
                    })
                })
        })
        .or_else(|| audio_tracks.iter().find(|t| t.is_default))
        .or_else(|| audio_tracks.first());

    // 2. Resolve preferred Subtitle track (external sidecar or embedded)
    let mut selected_ext_sub: Option<ExternalSubtitleRecord> = None;
    let mut selected_emb_sub: Option<&MediaStreamTrack> = None;

    if let Some(ext_id) = requested_external_sub_id {
        selected_ext_sub = file
            .external_subtitles
            .iter()
            .find(|s| s.id == ext_id)
            .cloned();
    } else if let Some(idx) = requested_sub_idx {
        if idx >= 0 {
            selected_emb_sub = subtitle_tracks.iter().find(|t| t.index == idx);
        }
    } else if prefs.map(|p| p.subtitles_enabled).unwrap_or(true) {
        if let Some(pref_lang) = prefs.and_then(|p| p.preferred_sub_lang.as_deref()) {
            if !pref_lang.eq_ignore_ascii_case("off") {
                let prefer_ass = prefs
                    .and_then(|p| p.preferred_sub_format.as_deref())
                    .map(|f| f.eq_ignore_ascii_case("ass"))
                    .unwrap_or(true);

                // Check external subtitles first if format matches preference
                selected_ext_sub = file
                    .external_subtitles
                    .iter()
                    .filter(|s| {
                        s.language_code
                            .as_deref()
                            .map(|l| lang_matches(l, pref_lang))
                            .unwrap_or(false)
                    })
                    .min_by_key(|s| {
                        if prefer_ass && matches!(s.format.as_str(), "ass" | "ssa") {
                            0
                        } else {
                            1
                        }
                    })
                    .cloned();

                if selected_ext_sub.is_none() {
                    selected_emb_sub = subtitle_tracks
                        .iter()
                        .filter(|t| {
                            t.language
                                .as_deref()
                                .map(|l| lang_matches(l, pref_lang))
                                .unwrap_or(false)
                        })
                        .min_by_key(|t| {
                            if prefer_ass && matches!(t.codec_name.as_str(), "ass" | "ssa") {
                                0
                            } else {
                                1
                            }
                        });
                }
            }
        } else {
            selected_emb_sub = subtitle_tracks.iter().find(|t| t.is_default);
        }
    }

    // 3. Evaluate Subtitle delivery strategy (prefer Native > JASSUB WASM > WebVTT > Burn-In!)
    let active_sub_codec: Option<String> = selected_ext_sub
        .as_ref()
        .map(|s| s.format.to_ascii_lowercase())
        .or_else(|| selected_emb_sub.map(|t| t.codec_name.clone()));

    let subtitle_delivery = match active_sub_codec.as_deref() {
        None => SubtitleDeliveryMode::None,
        Some(codec) => {
            if caps
                .native_subtitles
                .iter()
                .any(|c| c.eq_ignore_ascii_case(codec))
            {
                SubtitleDeliveryMode::Native
            } else if matches!(codec, "ass" | "ssa") && caps.supports_jassub {
                SubtitleDeliveryMode::JassubWasm
            } else if matches!(codec, "srt" | "subrip" | "webvtt" | "vtt" | "mov_text" | "ass" | "ssa")
                && caps.supports_webvtt
            {
                SubtitleDeliveryMode::WebVtt
            } else {
                // Bitmap subtitles (PGS / VobSub) on a client without native support -> burn-in
                SubtitleDeliveryMode::BurnIn
            }
        }
    };

    // 4. Evaluate Container, Video Codec, Bit-Depth, Bitrate, and Audio Codec
    let ext = file.extension.to_ascii_lowercase();
    let container_ok = caps.containers.iter().any(|c| c.eq_ignore_ascii_case(&ext));

    let v_codec = file
        .video_codec
        .as_deref()
        .or(file.video_codec_hint.as_deref())
        .unwrap_or("h264")
        .to_ascii_lowercase();
    let bit_depth = file.video_bit_depth.unwrap_or(8);

    // Special guard: 10-bit H.264 (Hi10P, very common in older anime!) is NEVER hardware-decoded
    // by browsers/Smart-TVs/iOS — only native `libmpv` handles Hi10P Direct Play!
    let hi10p_incompatible = v_codec == "h264" && bit_depth > 8 && caps.profile != "native_mpv";

    let video_codec_ok = !hi10p_incompatible
        && caps.video_codecs.iter().any(|c| c.eq_ignore_ascii_case(&v_codec))
        && bit_depth <= caps.max_video_bit_depth;

    let bitrate_ok = match (caps.max_bitrate_bps, file.bitrate_bps) {
        (Some(max_br), Some(file_br)) => file_br <= max_br,
        _ => true,
    };

    let audio_codec = selected_audio
        .map(|a| a.codec_name.as_str())
        .unwrap_or("aac");
    let audio_ok = caps
        .audio_codecs
        .iter()
        .any(|c| c.eq_ignore_ascii_case(audio_codec));
    // Inside fMP4 HLS segments, ONLY AAC (`mp4a.40.2`) is universally accepted by Chrome MSE,
    // Android Chrome, iOS Safari & LG webOS — copying MP3/Opus/Vorbis triggers `bufferAddCodecError`!
    let hls_audio_copy = audio_ok && audio_codec.eq_ignore_ascii_case("aac");

    let needs_burnin = subtitle_delivery == SubtitleDeliveryMode::BurnIn;

    // Decision Tree
    if container_ok && video_codec_ok && audio_ok && bitrate_ok && !needs_burnin {
        return PlaybackDecision {
            mode: PlaybackMode::DirectPlay,
            reason: format!("Direct Play ({ext}, {v_codec} {bit_depth}-bit, {audio_codec})"),
            video_copy: true,
            audio_copy: true,
            video_encoder: None,
            source_video_codec: Some(v_codec),
            selected_audio_index: selected_audio.map(|a| a.index),
            selected_subtitle_index: selected_emb_sub.map(|s| s.index),
            selected_external_subtitle: selected_ext_sub,
            subtitle_delivery,
            audio_tracks,
            subtitle_tracks,
            font_attachments,
        };
    }

    if video_codec_ok && bitrate_ok && !needs_burnin {
        let reason = if !container_ok && !hls_audio_copy {
            format!("Direct Stream Remux (container '{ext}' -> fMP4/HLS, video copy {v_codec}, audio '{audio_codec}' -> AAC)")
        } else if !container_ok {
            format!("Direct Stream Remux (container '{ext}' -> fMP4/HLS, video+audio lossless copy)")
        } else {
            format!("Direct Stream Remux (video lossless copy {v_codec}, audio '{audio_codec}' -> AAC)")
        };
        return PlaybackDecision {
            mode: PlaybackMode::DirectStreamRemux,
            reason,
            video_copy: true,
            audio_copy: hls_audio_copy,
            video_encoder: None,
            source_video_codec: Some(v_codec),
            selected_audio_index: selected_audio.map(|a| a.index),
            selected_subtitle_index: selected_emb_sub.map(|s| s.index),
            selected_external_subtitle: selected_ext_sub,
            subtitle_delivery,
            audio_tracks,
            subtitle_tracks,
            font_attachments,
        };
    }

    let enc = hw.preferred_h264_encoder.clone();
    let mut reasons = Vec::new();
    if hi10p_incompatible {
        reasons.push("10-bit H.264 (Hi10P) requires transcode on non-mpv client".into());
    } else if !video_codec_ok {
        reasons.push(format!("video codec '{v_codec}' ({bit_depth}-bit) unsupported by client"));
    }
    if !bitrate_ok {
        reasons.push("bitrate exceeds client limit".into());
    }
    if needs_burnin {
        reasons.push("bitmap subtitle requires burn-in".into());
    }

    PlaybackDecision {
        mode: PlaybackMode::HardwareTranscode,
        reason: format!("Hardware Transcode via '{enc}' ({})", reasons.join("; ")),
        video_copy: false,
        audio_copy: hls_audio_copy,
        video_encoder: Some(enc),
        source_video_codec: Some(v_codec),
        selected_audio_index: selected_audio.map(|a| a.index),
        selected_subtitle_index: selected_emb_sub.map(|s| s.index),
        selected_external_subtitle: selected_ext_sub,
        subtitle_delivery,
        audio_tracks,
        subtitle_tracks,
        font_attachments,
    }
}

fn lang_matches(stream_lang: &str, pref: &str) -> bool {
    let norm = |s: &str| match s.to_ascii_lowercase().as_str() {
        "de" | "deu" | "ger" | "german" | "deutsch" => "deu",
        "en" | "eng" | "english" => "eng",
        "ja" | "jp" | "jpn" | "japanese" => "jpn",
        "fr" | "fra" | "fre" => "fra",
        "es" | "spa" => "spa",
        other => {
            if other == "und" {
                "und"
            } else {
                ""
            }
        }
    };
    let a = norm(stream_lang);
    let b = norm(pref);
    if !a.is_empty() && !b.is_empty() {
        a == b
    } else {
        stream_lang.eq_ignore_ascii_case(pref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_anime_mkv(video_codec: &str, bit_depth: i64, audio_codec: &str, sub_codec: &str) -> MediaFileRecord {
        let streams = serde_json::json!([
            {"index": 0, "codec_type": "video", "codec_name": video_codec},
            {"index": 1, "codec_type": "audio", "codec_name": audio_codec, "tags": {"language": "jpn"}, "disposition": {"default": 1}},
            {"index": 2, "codec_type": "subtitle", "codec_name": sub_codec, "tags": {"language": "deu"}, "disposition": {"default": 1}}
        ]);
        MediaFileRecord {
            id: "f1".into(),
            storage_source_id: "s1".into(),
            media_item_id: "m1".into(),
            episode_id: Some("e1".into()),
            relative_path: "ep01.mkv".into(),
            absolute_path: "/tmp/ep01.mkv".into(),
            file_name: "ep01.mkv".into(),
            extension: "mkv".into(),
            size_bytes: 1_000_000,
            mtime_unix: 100,
            content_hash: "v1:abc".into(),
            availability: "online".into(),
            media_role: "primary".into(),
            companion_preview_path: None,
            companion_preview_size: None,
            track_number: None,
            disc_number: None,
            release_group: None,
            resolution_label: Some("1080p".into()),
            video_codec_hint: Some(video_codec.into()),
            source_hint: None,
            edition_tag: None,
            container_format: Some("matroska,webm".into()),
            duration_ms: Some(1_440_000),
            bitrate_bps: Some(4_000_000),
            width: Some(1920),
            height: Some(1080),
            video_codec: Some(video_codec.into()),
            video_profile: None,
            video_bit_depth: Some(bit_depth),
            hdr_format: Some("sdr".into()),
            streams_json: streams.to_string(),
            chapters_json: "[]".into(),
            extra_meta_json: "{}".into(),
            ffprobe_probed_at: Some(100),
            external_subtitles: vec![],
        }
    }

    fn fake_hw() -> HardwareCapabilities {
        HardwareCapabilities {
            ffmpeg_available: true,
            ffprobe_available: true,
            h264_encoders: vec!["h264_nvenc".into(), "libx264".into()],
            hevc_encoders: vec!["hevc_nvenc".into()],
            preferred_h264_encoder: "h264_nvenc".into(),
            preferred_hevc_encoder: Some("hevc_nvenc".into()),
        }
    }

    #[test]
    fn native_mpv_direct_plays_10bit_hevc_mkv_with_ass_subtitles() {
        let file = sample_anime_mkv("hevc", 10, "flac", "ass");
        let caps = ClientCapabilities::from_preset("native_mpv");
        let dec = negotiate_playback(&file, &caps, &fake_hw(), None, None, None, None);
        assert_eq!(dec.mode, PlaybackMode::DirectPlay);
        assert_eq!(dec.subtitle_delivery, SubtitleDeliveryMode::Native);
    }

    #[test]
    fn safari_remuxes_10bit_hevc_mkv_losslessly_and_uses_jassub_for_ass() {
        let file = sample_anime_mkv("hevc", 10, "aac", "ass");
        let caps = ClientCapabilities::from_preset("web_safari");
        let dec = negotiate_playback(&file, &caps, &fake_hw(), None, None, None, None);
        assert_eq!(dec.mode, PlaybackMode::DirectStreamRemux);
        assert!(dec.video_copy);
        assert!(dec.audio_copy);
        assert_eq!(dec.subtitle_delivery, SubtitleDeliveryMode::JassubWasm);
    }

    #[test]
    fn old_anime_hi10p_h264_or_divx_triggers_hw_transcode_on_web_but_direct_plays_on_mpv() {
        let hi10p = sample_anime_mkv("h264", 10, "aac", "ass");
        let mpv_dec = negotiate_playback(
            &hi10p,
            &ClientCapabilities::from_preset("native_mpv"),
            &fake_hw(),
            None,
            None,
            None,
            None,
        );
        assert_eq!(mpv_dec.mode, PlaybackMode::DirectPlay);

        let tv_dec = negotiate_playback(
            &hi10p,
            &ClientCapabilities::from_preset("smart_tv"),
            &fake_hw(),
            None,
            None,
            None,
            None,
        );
        assert_eq!(tv_dec.mode, PlaybackMode::HardwareTranscode);
        assert_eq!(tv_dec.video_encoder.as_deref(), Some("h264_nvenc"));
        assert_eq!(tv_dec.subtitle_delivery, SubtitleDeliveryMode::JassubWasm);
    }
}
