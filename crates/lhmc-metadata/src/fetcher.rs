use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{debug, info};

const MAX_IMAGE_DOWNLOAD_BYTES: u64 = 12_000_000;

use crate::audio_tag::{self, detect_image_ext};
use crate::epub;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchedMetadata {
    pub source: String,
    pub poster_path: Option<PathBuf>,
    pub backdrop_path: Option<PathBuf>,
    pub logo_path: Option<PathBuf>,
    pub overview: Option<String>,
    pub release_year: Option<i64>,
    pub genres: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CoverLookupRequest {
    pub media_id: String,
    pub kind: String,
    pub title: String,
    pub artist_or_author: Option<String>,
    pub release_year: Option<i64>,
    pub primary_file_path: Option<PathBuf>,
    pub episode_count: i64,
    pub custom_query: Option<String>,
    pub force_online: bool,
}

/// Universal, zero-API-key Cover-Art & Metadata resolver across all 6 library types:
/// - `movie`:      Local art -> Cinemeta (IMDb/MetaHub Poster + Backdrop + Logo) -> TVMaze
/// - `series`:     Local art -> Cinemeta Series -> TVMaze -> Apple iTunes DE TV
/// - `anime`:      Local art -> AniList (scored + alias map) -> Cinemeta (Western animation & movies) -> TVMaze
/// - `music`:      Local folder art -> Embedded Audio Tags (lofty) -> Deezer (anti-karaoke) -> iTunes DE -> MusicBrainz + Cover Art Archive
/// - `book`:       Embedded EPUB cover -> Local folder art -> Apple iTunes DE eBooks -> Open Library
/// - `audiobook`:  Local folder art -> Embedded Audio Tags -> Apple iTunes DE Audiobooks -> Deezer -> iTunes DE eBooks -> Open Library
///
/// Every downloaded image is verified by magic bytes (JPEG/PNG/WebP) and cached permanently
/// on the local SSD (`./data/cache/posters/`) so LHMC stays 100% offline-capable afterwards.
pub struct OnlineMetadataFetcher {
    client: Client,
    posters_dir: PathBuf,
}

impl OnlineMetadataFetcher {
    pub fn new(cache_root: &Path) -> Self {
        let posters_dir = cache_root.join("posters");
        let _ = std::fs::create_dir_all(&posters_dir);
        let client = Client::builder()
            .timeout(Duration::from_secs(12))
            .redirect(Policy::custom(|attempt| {
                if attempt.previous().len() >= 4 {
                    attempt.error("too many redirects")
                } else if is_allowed_metadata_url(attempt.url().as_str()) {
                    attempt.follow()
                } else {
                    attempt.error("blocked redirect to non-allowlisted host")
                }
            }))
            .user_agent("LHMC-LocalHostMediaCentre/0.4 (+https://local.lhmc)")
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            posters_dir,
        }
    }

    /// Full universal resolver: checks local embedded/folder artwork first (unless `force_online`),
    /// then queries the optimal zero-key provider chain for each of the 6 media kinds.
    pub fn resolve_cover(&self, req: &CoverLookupRequest) -> Option<FetchedMetadata> {
        // 0. Local-first extraction (zero network, instant, lossless!)
        if !req.force_online {
            if let Some(local) = self.try_local_artwork(req) {
                return Some(local);
            }
        }

        let raw_query = req
            .custom_query
            .as_deref()
            .filter(|q| !q.trim().is_empty())
            .unwrap_or(&req.title);
        let cleaned = clean_search_title(raw_query);
        if cleaned.len() < 2 {
            return None;
        }

        match req.kind.as_str() {
            "movie" => self.resolve_movie(&req.media_id, &cleaned, req.release_year),
            "series" => self.resolve_series(&req.media_id, &cleaned, req.release_year),
            "anime" => self.resolve_anime(
                &req.media_id,
                &cleaned,
                req.release_year,
                req.episode_count,
            ),
            "music" => self.resolve_music(req, &cleaned),
            "book" => self.resolve_book(req, &cleaned),
            "audiobook" => self.resolve_audiobook(req, &cleaned),
            _ => None,
        }
    }

    /// Fetches clean cover art bytes specifically for an individual audio track (used when
    /// embedding ID3v2.3 / FLAC / MP4 cover art directly into loose artist-folder `.mp3` files).
    pub fn fetch_track_cover_bytes(
        &self,
        artist: &str,
        album: Option<&str>,
        track_title: Option<&str>,
    ) -> Option<Vec<u8>> {
        let clean_artist = clean_artist_name(artist);
        if clean_artist.len() < 2 {
            return None;
        }

        // 1. If the file has a distinct album tag, look up album art directly
        if let Some(alb) = album.map(clean_music_label).filter(|a| {
            a.len() >= 2 && !a.eq_ignore_ascii_case(&clean_artist) && !is_generic_album_name(a)
        }) {
            if let Some(url) = self.find_deezer_album_art(&clean_artist, &alb)
                .or_else(|| self.find_itunes_music_art(&clean_artist, Some(&alb), None))
            {
                if let Some(bytes) = self.download_verified_bytes(&url) {
                    return Some(bytes);
                }
            }
        }

        // 2. Look up by artist + track title (ideal for `E:\Musik\<Artist>\<Song>.mp3`)
        if let Some(track) = track_title.map(clean_music_label).filter(|t| t.len() >= 2) {
            if let Some(url) = self.find_deezer_track_art(&clean_artist, &track)
                .or_else(|| self.find_itunes_music_art(&clean_artist, None, Some(&track)))
            {
                if let Some(bytes) = self.download_verified_bytes(&url) {
                    return Some(bytes);
                }
            }
        }

        // 3. Fallback: artist's best album or official artist portrait
        let url = self
            .find_deezer_artist_or_top_album_art(&clean_artist)
            .or_else(|| self.find_itunes_music_art(&clean_artist, None, None))?;
        self.download_verified_bytes(&url)
    }

    // ========================================================================
    // LOCAL ARTWORK EXTRACTION (EPUB, EMBEDDED AUDIO TAGS, FOLDER COVERS)
    // ========================================================================

    fn try_local_artwork(&self, req: &CoverLookupRequest) -> Option<FetchedMetadata> {
        let file_path = req.primary_file_path.as_ref()?;
        if !file_path.exists() {
            return None;
        }

        // 1. E-Book (`.epub`): extract embedded cover directly into permanent SSD cache!
        if req.kind == "book" {
            let ext = file_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "epub" {
                if let Some(meta) = epub::parse_epub(file_path, true) {
                    if let Some((img_ext, bytes)) = meta.cover_bytes {
                        if let Some(saved) = self.save_bytes(&req.media_id, "poster", &img_ext, &bytes) {
                            return Some(FetchedMetadata {
                                source: "embedded_epub_cover".into(),
                                poster_path: Some(saved),
                                backdrop_path: None,
                                logo_path: None,
                                overview: meta.description,
                                release_year: meta.year.map(i64::from),
                                genres: Vec::new(),
                            });
                        }
                    }
                }
            }
        }

        // 2. Audio (`music` / `audiobook`): check local folder cover first, then embedded ID3/FLAC/MP4 cover
        if matches!(req.kind.as_str(), "music" | "audiobook") {
            if let Some(folder_art) = find_local_folder_cover(file_path, false) {
                return Some(FetchedMetadata {
                    source: "local_folder_art".into(),
                    poster_path: Some(folder_art),
                    backdrop_path: None,
                    logo_path: None,
                    overview: None,
                    release_year: None,
                    genres: Vec::new(),
                });
            }
            if let Some(tags) = audio_tag::read_audio_tags(file_path, true) {
                if let Some((img_ext, bytes)) = tags.cover {
                    if let Some(saved) = self.save_bytes(&req.media_id, "poster", &img_ext, &bytes) {
                        return Some(FetchedMetadata {
                            source: "embedded_audio_tag".into(),
                            poster_path: Some(saved),
                            backdrop_path: None,
                            logo_path: None,
                            overview: None,
                            release_year: tags.year.map(i64::from),
                            genres: Vec::new(),
                        });
                    }
                }
            }
        }

        // 3. Video (`movie` / `series` / `anime`): check local poster/fanart in media directory
        if matches!(req.kind.as_str(), "movie" | "series" | "anime") {
            if let Some(poster) = find_local_folder_cover(file_path, true) {
                let backdrop = find_local_backdrop(file_path);
                return Some(FetchedMetadata {
                    source: "local_folder_art".into(),
                    poster_path: Some(poster),
                    backdrop_path: backdrop,
                    logo_path: None,
                    overview: None,
                    release_year: None,
                    genres: Vec::new(),
                });
            }
        }

        None
    }

    // ========================================================================
    // MOVIES / SERIES / ANIME
    // ========================================================================

    fn resolve_movie(
        &self,
        media_id: &str,
        title: &str,
        year: Option<i64>,
    ) -> Option<FetchedMetadata> {
        for q in query_variants(title) {
            if let Some(meta) = self.fetch_cinemeta(media_id, "movie", &q, year, 0.34) {
                return Some(meta);
            }
        }
        // Fallback: miniseries / TV specials placed under Movies
        for q in query_variants(title) {
            if let Some(meta) = self.fetch_cinemeta(media_id, "series", &q, year, 0.62) {
                return Some(meta);
            }
        }
        self.fetch_tvmaze(media_id, title, 0.65)
    }

    fn resolve_series(
        &self,
        media_id: &str,
        title: &str,
        year: Option<i64>,
    ) -> Option<FetchedMetadata> {
        for q in query_variants(title) {
            if let Some(meta) = self.fetch_cinemeta(media_id, "series", &q, year, 0.34) {
                return Some(meta);
            }
        }
        for q in query_variants(title) {
            if let Some(meta) = self.fetch_tvmaze(media_id, &q, 0.45) {
                return Some(meta);
            }
        }
        for q in query_variants(title) {
            if let Some(meta) = self.fetch_itunes_tv(media_id, &q) {
                return Some(meta);
            }
        }
        None
    }

    fn resolve_anime(
        &self,
        media_id: &str,
        title: &str,
        year: Option<i64>,
        episode_count: i64,
    ) -> Option<FetchedMetadata> {
        let effective = anime_alias(title).unwrap_or(title);

        // 1. AniList with strict title matching (high-res poster + banner backdrop)
        for q in query_variants(effective) {
            if let Some(meta) = self.fetch_anilist(media_id, &q, year) {
                return Some(meta);
            }
        }

        // 2. Cinemeta — cleanly covers Western animation & animated movies
        //    (e.g., Die Simpsons, Alfred J Kwak, Asterix bei den Briten, Aladdin, Wonder Woman Bloodlines)
        let order = if episode_count <= 1 {
            ["movie", "series"]
        } else {
            ["series", "movie"]
        };
        for ctype in order {
            for q in query_variants(effective) {
                if let Some(meta) = self.fetch_cinemeta(media_id, ctype, &q, year, 0.36) {
                    return Some(meta);
                }
            }
        }

        // 3. TVMaze fallback
        for q in query_variants(effective) {
            if let Some(meta) = self.fetch_tvmaze(media_id, &q, 0.48) {
                return Some(meta);
            }
        }
        None
    }

    // ========================================================================
    // MUSIC / BOOKS / AUDIOBOOKS
    // ========================================================================

    fn resolve_music(&self, req: &CoverLookupRequest, cleaned_title: &str) -> Option<FetchedMetadata> {
        // Inspect primary audio file tags via lofty (fast <1ms read) to uncover true Artist & Album!
        let tag_info = req
            .primary_file_path
            .as_deref()
            .filter(|p| p.exists())
            .and_then(|p| audio_tag::read_audio_tags(p, false));

        let artist_raw = req
            .artist_or_author
            .as_deref()
            .or_else(|| tag_info.as_ref().and_then(|t| t.album_artist.as_deref()))
            .or_else(|| tag_info.as_ref().and_then(|t| t.artist.as_deref()))
            .unwrap_or(cleaned_title);
        let artist = clean_artist_name(artist_raw);

        let tag_album = tag_info
            .as_ref()
            .and_then(|t| t.album.as_deref())
            .map(clean_music_label)
            .filter(|a| a.len() >= 2 && !is_generic_album_name(a));

        let item_album = if !cleaned_title.eq_ignore_ascii_case(&artist)
            && !cleaned_title.eq_ignore_ascii_case(artist_raw)
            && !is_generic_album_name(cleaned_title)
        {
            Some(clean_music_label(cleaned_title))
        } else {
            tag_album
        };

        let track_hint = tag_info
            .as_ref()
            .and_then(|t| t.title.clone())
            .or_else(|| {
                req.primary_file_path
                    .as_deref()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                    .map(String::from)
            })
            .map(|s| clean_music_label(&s))
            .filter(|s| s.len() >= 2 && !s.eq_ignore_ascii_case(&artist));

        // 1. If we have a real album name distinct from artist: Deezer Album -> iTunes DE Album -> MusicBrainz CAA
        if let Some(ref alb) = item_album {
            if let Some(url) = self.find_deezer_album_art(&artist, alb) {
                if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                    info!(artist = %artist, album = %alb, "Cached Music album cover from Deezer");
                    return Some(FetchedMetadata {
                        source: "deezer_cache".into(),
                        poster_path: Some(poster),
                        backdrop_path: None,
                        logo_path: None,
                        overview: None,
                        release_year: req.release_year,
                        genres: Vec::new(),
                    });
                }
            }
            if let Some(url) = self.find_itunes_music_art(&artist, Some(alb), None) {
                if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                    info!(artist = %artist, album = %alb, "Cached Music album cover from iTunes DE");
                    return Some(FetchedMetadata {
                        source: "itunes_de_cache".into(),
                        poster_path: Some(poster),
                        backdrop_path: None,
                        logo_path: None,
                        overview: None,
                        release_year: req.release_year,
                        genres: Vec::new(),
                    });
                }
            }
        }

        // 2. Artist-folder (e.g. `E:\Musik\Ratty\Living on Video.mp3`): look up track cover first,
        //    then artist's official album/portrait!
        if let Some(ref track) = track_hint {
            if let Some(url) = self.find_deezer_track_art(&artist, track) {
                if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                    info!(artist = %artist, track = %track, "Cached Music cover from Deezer track");
                    return Some(FetchedMetadata {
                        source: "deezer_cache".into(),
                        poster_path: Some(poster),
                        backdrop_path: None,
                        logo_path: None,
                        overview: None,
                        release_year: req.release_year,
                        genres: Vec::new(),
                    });
                }
            }
            if let Some(url) = self.find_itunes_music_art(&artist, None, Some(track)) {
                if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                    info!(artist = %artist, track = %track, "Cached Music cover from iTunes DE track");
                    return Some(FetchedMetadata {
                        source: "itunes_de_cache".into(),
                        poster_path: Some(poster),
                        backdrop_path: None,
                        logo_path: None,
                        overview: None,
                        release_year: req.release_year,
                        genres: Vec::new(),
                    });
                }
            }
        }

        // 3. Artist top album or official artist portrait (Deezer -> iTunes DE -> MusicBrainz CAA)
        if let Some(url) = self.find_deezer_artist_or_top_album_art(&artist) {
            if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                info!(artist = %artist, "Cached Music artist cover from Deezer");
                return Some(FetchedMetadata {
                    source: "deezer_cache".into(),
                    poster_path: Some(poster),
                    backdrop_path: None,
                    logo_path: None,
                    overview: None,
                    release_year: req.release_year,
                    genres: Vec::new(),
                });
            }
        }
        if let Some(url) = self.find_itunes_music_art(&artist, None, None) {
            if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                info!(artist = %artist, "Cached Music artist cover from iTunes DE");
                return Some(FetchedMetadata {
                    source: "itunes_de_cache".into(),
                    poster_path: Some(poster),
                    backdrop_path: None,
                    logo_path: None,
                    overview: None,
                    release_year: req.release_year,
                    genres: Vec::new(),
                });
            }
        }
        if let Some(url) = self.find_musicbrainz_cover_art(&artist, item_album.as_deref()) {
            if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                info!(artist = %artist, "Cached Music cover from MusicBrainz Cover Art Archive");
                return Some(FetchedMetadata {
                    source: "musicbrainz_caa_cache".into(),
                    poster_path: Some(poster),
                    backdrop_path: None,
                    logo_path: None,
                    overview: None,
                    release_year: req.release_year,
                    genres: Vec::new(),
                });
            }
        }

        None
    }

    fn resolve_book(&self, req: &CoverLookupRequest, cleaned_title: &str) -> Option<FetchedMetadata> {
        let author = req
            .artist_or_author
            .as_deref()
            .map(normalize_author_name)
            .filter(|a| a.len() >= 2);

        // 1. Apple iTunes DE eBooks (strong German book catalog!)
        if let Some(meta) = self.fetch_itunes_ebook(&req.media_id, cleaned_title, author.as_deref()) {
            return Some(meta);
        }

        // 2. Open Library (worldwide + classic editions)
        self.fetch_openlibrary(&req.media_id, cleaned_title, author.as_deref())
    }

    fn resolve_audiobook(
        &self,
        req: &CoverLookupRequest,
        cleaned_title: &str,
    ) -> Option<FetchedMetadata> {
        let author = req
            .artist_or_author
            .as_deref()
            .map(normalize_author_name)
            .filter(|a| a.len() >= 2);

        // 1. Apple iTunes DE Audiobooks (official German Hörbücher!)
        if let Some(meta) =
            self.fetch_itunes_audiobook(&req.media_id, cleaned_title, author.as_deref())
        {
            return Some(meta);
        }

        // 2. Deezer (huge German Hörbuch & Kabarett catalog!)
        let deezer_q = match author {
            Some(ref a) => format!("{a} {cleaned_title}"),
            None => cleaned_title.to_string(),
        };
        if let Some(url) = self.find_deezer_generic_album_art(&deezer_q, cleaned_title) {
            if let Some(poster) = self.download_image(&req.media_id, "poster", &url) {
                info!(title = %cleaned_title, "Cached Audiobook cover from Deezer");
                return Some(FetchedMetadata {
                    source: "deezer_cache".into(),
                    poster_path: Some(poster),
                    backdrop_path: None,
                    logo_path: None,
                    overview: None,
                    release_year: req.release_year,
                    genres: Vec::new(),
                });
            }
        }

        // 3. Fallback to official book cover (iTunes DE eBooks -> Open Library)
        self.resolve_book(req, cleaned_title)
    }

    // ========================================================================
    // PROVIDER IMPLEMENTATIONS
    // ========================================================================

    /// Cinemeta (IMDb-indexed public catalog + MetaHub Poster/Backdrop/Logo, zero API key!).
    /// Handles German & English titles seamlessly (e.g. "12 Uhr Mittags" -> High Noon,
    /// "Asterix bei den Briten" -> Asterix in Britain, "Irgendwie und Sowieso", "Babylon Berlin").
    fn fetch_cinemeta(
        &self,
        media_id: &str,
        ctype: &str, // "movie" | "series"
        query: &str,
        year: Option<i64>,
        min_score: f64,
    ) -> Option<FetchedMetadata> {
        let encoded = url_encode_segment(query);
        let search_url =
            format!("https://v3-cinemeta.strem.io/catalog/{ctype}/top/search={encoded}.json");
        let resp: Value = self.get_json(&search_url)?;
        let metas = resp.get("metas")?.as_array()?;
        if metas.is_empty() {
            return None;
        }

        // Rank returned candidates by year + title match + Cinemeta's own relevance order
        // (Remember: Cinemeta's top result already resolves German localized titles like
        // "12 Uhr Mittags" -> "High Noon" whose English string differs from the German query!)
        let mut best: Option<(f64, &Value)> = None;
        for (idx, m) in metas.iter().take(8).enumerate() {
            let Some(imdb_id) = m.get("id").and_then(Value::as_str) else {
                continue;
            };
            if !is_valid_imdb_id(imdb_id) {
                continue;
            }
            let cand_name = m.get("name").and_then(Value::as_str).unwrap_or("");
            let cand_year = parse_year_prefix(m.get("releaseInfo").and_then(Value::as_str));

            let mut score = title_similarity(query, cand_name);
            // Cinemeta search engine already maps localized German -> English IMDb titles on rank 0
            if idx == 0 {
                score = score.max(0.45);
                score += 0.12;
            } else if idx == 1 {
                score += 0.04;
            }

            if let (Some(want_y), Some(got_y)) = (year, cand_year) {
                let diff = (want_y - got_y).abs();
                if diff == 0 {
                    score += 0.35;
                } else if diff == 1 {
                    score += 0.20;
                } else if diff >= 10 {
                    score -= 0.28;
                } else if diff >= 4 {
                    score -= 0.12;
                }
            }

            if best.map(|(s, _)| score > s).unwrap_or(true) {
                best = Some((score, m));
            }
        }

        let (best_score, chosen) = best?;
        if best_score < min_score {
            return None;
        }
        let imdb_id = chosen.get("id")?.as_str()?;

        // Fetch full Cinemeta detail record for description, genres, backdrop & transparent logo
        let detail_url = format!("https://v3-cinemeta.strem.io/meta/{ctype}/{imdb_id}.json");
        let detail_json = self.get_json(&detail_url);
        let meta_obj = detail_json
            .as_ref()
            .and_then(|v| v.get("meta"))
            .unwrap_or(chosen);

        // Upgrade `/poster/small/` -> `/poster/medium/` JPEG (crisp ~500x750, universal webOS 4.5 compat!)
        let poster_url = meta_obj
            .get("poster")
            .and_then(Value::as_str)
            .map(|u| u.replace("/poster/small/", "/poster/medium/"))
            .unwrap_or_else(|| format!("https://images.metahub.space/poster/medium/{imdb_id}/img"));
        let backdrop_url = meta_obj
            .get("background")
            .and_then(Value::as_str)
            .map(String::from)
            .unwrap_or_else(|| {
                format!("https://images.metahub.space/background/medium/{imdb_id}/img")
            });
        let logo_url = meta_obj
            .get("logo")
            .and_then(Value::as_str)
            .map(String::from);

        let poster_path = self.download_image(media_id, "poster", &poster_url);
        let backdrop_path = self.download_image(media_id, "backdrop", &backdrop_url);
        let logo_path = logo_url
            .as_deref()
            .and_then(|u| self.download_image(media_id, "logo", u));

        let overview = meta_obj
            .get("description")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let release_year =
            parse_year_prefix(meta_obj.get("releaseInfo").and_then(Value::as_str)).or(year);
        let genres = extract_string_array(meta_obj.get("genres"));

        if poster_path.is_none() && overview.is_none() {
            return None;
        }
        info!(
            title = %query,
            imdb_id = %imdb_id,
            ctype = %ctype,
            "Cached poster/backdrop/logo from Cinemeta"
        );
        Some(FetchedMetadata {
            source: "cinemeta_cache".into(),
            poster_path,
            backdrop_path,
            logo_path,
            overview,
            release_year,
            genres,
        })
    }

    /// AniList GraphQL API with multi-candidate scoring across romaji, english & synonyms
    /// so non-anime cartoons (e.g. Asterix, Die Simpsons) never match a wrong Japanese anime!
    fn fetch_anilist(
        &self,
        media_id: &str,
        title: &str,
        year: Option<i64>,
    ) -> Option<FetchedMetadata> {
        let query = r#"
            query ($search: String) {
              Page(page: 1, perPage: 6) {
                media(search: $search, type: ANIME, sort: SEARCH_MATCH) {
                  title { romaji english native }
                  synonyms
                  description(asHtml: false)
                  seasonYear
                  genres
                  coverImage { extraLarge large }
                  bannerImage
                }
              }
            }
        "#;
        let body = serde_json::json!({
            "query": query,
            "variables": { "search": title }
        });
        let resp = self
            .client
            .post("https://graphql.anilist.co")
            .json(&body)
            .send()
            .ok()?;
        if resp.status().as_u16() == 429 {
            std::thread::sleep(Duration::from_secs(2));
            return None;
        }
        let val: Value = resp.json().ok()?;
        let items = val
            .get("data")?
            .get("Page")?
            .get("media")?
            .as_array()?;

        let mut best: Option<(f64, &Value)> = None;
        for m in items {
            let mut names: Vec<&str> = Vec::new();
            if let Some(t) = m.get("title") {
                if let Some(s) = t.get("romaji").and_then(Value::as_str) {
                    names.push(s);
                }
                if let Some(s) = t.get("english").and_then(Value::as_str) {
                    names.push(s);
                }
                if let Some(s) = t.get("native").and_then(Value::as_str) {
                    names.push(s);
                }
            }
            if let Some(syns) = m.get("synonyms").and_then(Value::as_array) {
                for s in syns.iter().filter_map(Value::as_str) {
                    names.push(s);
                }
            }
            let mut score = names
                .iter()
                .map(|n| title_similarity(title, n))
                .fold(0.0_f64, f64::max);

            if let (Some(want_y), Some(got_y)) = (year, m.get("seasonYear").and_then(Value::as_i64))
            {
                if (want_y - got_y).abs() <= 1 {
                    score += 0.18;
                } else if (want_y - got_y).abs() >= 8 {
                    score -= 0.15;
                }
            }

            if best.map(|(s, _)| score > s).unwrap_or(true) {
                best = Some((score, m));
            }
        }

        let (best_score, media) = best?;
        // Strict threshold prevents Western cartoons from matching unrelated Japanese titles!
        if best_score < 0.50 {
            debug!(title = %title, score = best_score, "AniList candidate rejected below confidence threshold");
            return None;
        }

        let poster_url = media
            .get("coverImage")
            .and_then(|c| c.get("extraLarge").or_else(|| c.get("large")))
            .and_then(Value::as_str);
        let backdrop_url = media.get("bannerImage").and_then(Value::as_str);

        let poster_path = poster_url.and_then(|u| self.download_image(media_id, "poster", u));
        let backdrop_path = backdrop_url.and_then(|u| self.download_image(media_id, "backdrop", u));

        let overview = media
            .get("description")
            .and_then(Value::as_str)
            .map(strip_html)
            .filter(|s| !s.is_empty());
        let release_year = media.get("seasonYear").and_then(Value::as_i64);
        let genres = extract_string_array(media.get("genres"));

        if poster_path.is_none() && overview.is_none() {
            return None;
        }
        info!(title = %title, score = format!("{best_score:.2}"), "Cached Anime poster/backdrop from AniList");
        Some(FetchedMetadata {
            source: "anilist_cache".into(),
            poster_path,
            backdrop_path,
            logo_path: None,
            overview,
            release_year,
            genres,
        })
    }

    /// TVMaze public REST API (`/search/shows` with scoring rather than blind `singlesearch`).
    fn fetch_tvmaze(
        &self,
        media_id: &str,
        title: &str,
        min_score: f64,
    ) -> Option<FetchedMetadata> {
        let resp: Value = self
            .client
            .get("https://api.tvmaze.com/search/shows")
            .query(&[("q", title)])
            .send()
            .ok()?
            .json()
            .ok()?;
        let arr = resp.as_array()?;

        let mut best: Option<(f64, &Value)> = None;
        for entry in arr.iter().take(6) {
            let Some(show) = entry.get("show") else {
                continue;
            };
            let name = show.get("name").and_then(Value::as_str).unwrap_or("");
            let score = title_similarity(title, name);
            if best.map(|(s, _)| score > s).unwrap_or(true) {
                best = Some((score, show));
            }
        }

        let (score, show) = best?;
        if score < min_score {
            return None;
        }

        let poster_url = show
            .get("image")
            .and_then(|img| img.get("original").or_else(|| img.get("medium")))
            .and_then(Value::as_str);

        let poster_path = poster_url.and_then(|u| self.download_image(media_id, "poster", u));
        let overview = show
            .get("summary")
            .and_then(Value::as_str)
            .map(strip_html)
            .filter(|s| !s.is_empty());
        let release_year = parse_year_prefix(show.get("premiered").and_then(Value::as_str));
        let genres = extract_string_array(show.get("genres"));

        if poster_path.is_none() && overview.is_none() {
            return None;
        }
        info!(title = %title, "Cached Series poster/metadata from TVMaze");
        Some(FetchedMetadata {
            source: "tvmaze_cache".into(),
            poster_path,
            backdrop_path: None,
            logo_path: None,
            overview,
            release_year,
            genres,
        })
    }

    fn fetch_itunes_tv(&self, media_id: &str, title: &str) -> Option<FetchedMetadata> {
        let resp: Value = self
            .client
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", title),
                ("media", "tvShow"),
                ("country", "DE"),
                ("limit", "5"),
            ])
            .send()
            .ok()?
            .json()
            .ok()?;
        let results = resp.get("results")?.as_array()?;
        let best = results.iter().find(|r| {
            let cname = r
                .get("collectionName")
                .or_else(|| r.get("artistName"))
                .and_then(Value::as_str)
                .unwrap_or("");
            title_similarity(title, cname) >= 0.45
        })?;

        let art_url = best
            .get("artworkUrl100")
            .and_then(Value::as_str)
            .map(|u| u.replace("100x100bb", "600x600bb"))?;
        let poster_path = self.download_image(media_id, "poster", &art_url)?;
        let overview = best
            .get("longDescription")
            .or_else(|| best.get("shortDescription"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string());
        let release_year = parse_year_prefix(best.get("releaseDate").and_then(Value::as_str));
        let genres = best
            .get("primaryGenreName")
            .and_then(Value::as_str)
            .map(|g| vec![g.to_string()])
            .unwrap_or_default();

        Some(FetchedMetadata {
            source: "itunes_de_cache".into(),
            poster_path: Some(poster_path),
            backdrop_path: None,
            logo_path: None,
            overview,
            release_year,
            genres,
        })
    }

    // ========================================================================
    // MUSIC PROVIDERS (DEEZER + ITUNES DE + MUSICBRAINZ COVER ART ARCHIVE)
    // ========================================================================

    fn find_deezer_album_art(&self, artist: &str, album: &str) -> Option<String> {
        let q = format!("artist:\"{artist}\" album:\"{album}\"");
        let resp: Value = self
            .client
            .get("https://api.deezer.com/search/album")
            .query(&[("q", q.as_str()), ("limit", "6")])
            .send()
            .ok()?
            .json()
            .ok()?;
        let list = resp.get("data")?.as_array()?;
        let mut best: Option<(f64, String)> = None;
        for item in list {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("");
            let cand_artist = item
                .get("artist")
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if is_junk_music_result(title, cand_artist) {
                continue;
            }
            let a_sim = artist_similarity(artist, cand_artist);
            let t_sim = title_similarity(album, title);
            if a_sim < 0.40 || t_sim < 0.35 {
                continue;
            }
            let Some(url) = pick_deezer_cover(item) else {
                continue;
            };
            let score = a_sim * 0.55 + t_sim * 0.45;
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, url));
            }
        }
        best.map(|(_, u)| u)
    }

    fn find_deezer_track_art(&self, artist: &str, track: &str) -> Option<String> {
        let q = format!("{artist} {track}");
        let resp: Value = self
            .client
            .get("https://api.deezer.com/search/track")
            .query(&[("q", q.as_str()), ("limit", "8")])
            .send()
            .ok()?
            .json()
            .ok()?;
        let list = resp.get("data")?.as_array()?;
        let mut best: Option<(f64, String)> = None;
        for item in list {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("");
            let cand_artist = item
                .get("artist")
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let album_title = item
                .get("album")
                .and_then(|a| a.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if is_junk_music_result(title, cand_artist) || is_junk_music_result(album_title, "") {
                continue;
            }
            let a_sim = artist_similarity(artist, cand_artist);
            let t_sim = title_similarity(track, title);
            if a_sim < 0.42 || t_sim < 0.30 {
                continue;
            }
            let Some(album) = item.get("album") else {
                continue;
            };
            let Some(url) = pick_deezer_cover(album) else {
                continue;
            };
            let score = a_sim * 0.55 + t_sim * 0.45;
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, url));
            }
        }
        best.map(|(_, u)| u)
    }

    fn find_deezer_artist_or_top_album_art(&self, artist: &str) -> Option<String> {
        // First try official artist album so square cover looks authentic
        if let Ok(resp) = self
            .client
            .get("https://api.deezer.com/search/album")
            .query(&[("q", artist), ("limit", "6")])
            .send()
        {
            if let Ok(val) = resp.json::<Value>() {
                if let Some(list) = val.get("data").and_then(Value::as_array) {
                    for item in list {
                        let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                        let cand_artist = item
                            .get("artist")
                            .and_then(|a| a.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if is_junk_music_result(title, cand_artist) {
                            continue;
                        }
                        if artist_similarity(artist, cand_artist) >= 0.65 {
                            if let Some(url) = pick_deezer_cover(item) {
                                return Some(url);
                            }
                        }
                    }
                }
            }
        }

        // Fallback: official Deezer artist portrait (`picture_xl` 1000x1000)
        let resp: Value = self
            .client
            .get("https://api.deezer.com/search/artist")
            .query(&[("q", artist), ("limit", "5")])
            .send()
            .ok()?
            .json()
            .ok()?;
        let list = resp.get("data")?.as_array()?;
        for item in list {
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            if is_junk_music_result("", name) {
                continue;
            }
            if artist_similarity(artist, name) >= 0.65 {
                let pic = item
                    .get("picture_xl")
                    .or_else(|| item.get("picture_big"))
                    .and_then(Value::as_str)
                    .filter(|u| !u.contains("/artist//") && !u.ends_with("/images/artist/"));
                if let Some(u) = pic {
                    return Some(u.to_string());
                }
            }
        }
        None
    }

    fn find_deezer_generic_album_art(&self, query: &str, expected_title: &str) -> Option<String> {
        let resp: Value = self
            .client
            .get("https://api.deezer.com/search/album")
            .query(&[("q", query), ("limit", "6")])
            .send()
            .ok()?
            .json()
            .ok()?;
        let list = resp.get("data")?.as_array()?;
        for item in list {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("");
            if title_similarity(expected_title, title) >= 0.35
                || title_similarity(query, title) >= 0.35
            {
                if let Some(u) = pick_deezer_cover(item) {
                    return Some(u);
                }
            }
        }
        None
    }

    fn find_itunes_music_art(
        &self,
        artist: &str,
        album: Option<&str>,
        track: Option<&str>,
    ) -> Option<String> {
        let (term, entity) = match (album, track) {
            (Some(alb), _) => (format!("{artist} {alb}"), "album"),
            (None, Some(tr)) => (format!("{artist} {tr}"), "song"),
            (None, None) => (artist.to_string(), "album"),
        };
        let resp: Value = self
            .client
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", term.as_str()),
                ("media", "music"),
                ("entity", entity),
                ("country", "DE"),
                ("limit", "6"),
            ])
            .send()
            .ok()?
            .json()
            .ok()?;
        let results = resp.get("results")?.as_array()?;
        for r in results {
            let cand_artist = r.get("artistName").and_then(Value::as_str).unwrap_or("");
            let cand_name = r
                .get("collectionName")
                .or_else(|| r.get("trackName"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if is_junk_music_result(cand_name, cand_artist) {
                continue;
            }
            if artist_similarity(artist, cand_artist) < 0.45 {
                continue;
            }
            if let Some(tr) = track {
                let tn = r.get("trackName").and_then(Value::as_str).unwrap_or("");
                if title_similarity(tr, tn) < 0.30 {
                    continue;
                }
            }
            if let Some(url) = r
                .get("artworkUrl100")
                .and_then(Value::as_str)
                .map(|u| u.replace("100x100bb", "600x600bb"))
            {
                return Some(url);
            }
        }
        None
    }

    fn find_musicbrainz_cover_art(&self, artist: &str, album: Option<&str>) -> Option<String> {
        let query = match album {
            Some(alb) => format!("artist:\"{artist}\" AND release:\"{alb}\""),
            None => format!("artist:\"{artist}\""),
        };
        let resp: Value = self
            .client
            .get("https://musicbrainz.org/ws/2/release/")
            .query(&[("query", query.as_str()), ("fmt", "json"), ("limit", "5")])
            .send()
            .ok()?
            .json()
            .ok()?;
        let releases = resp.get("releases")?.as_array()?;
        for rel in releases {
            let score = rel.get("score").and_then(Value::as_i64).unwrap_or(0);
            if score < 70 {
                continue;
            }
            let Some(mbid) = rel.get("id").and_then(Value::as_str) else {
                continue;
            };
            if !is_valid_uuid_like(mbid) {
                continue;
            }
            let caa_url = format!("https://coverartarchive.org/release/{mbid}/front-500");
            // Confirm CAA actually has a front cover for this release before returning
            if let Ok(head) = self.client.head(&caa_url).send() {
                if head.status().is_success() || head.status().is_redirection() {
                    return Some(caa_url);
                }
            }
        }
        None
    }

    // ========================================================================
    // BOOK & AUDIOBOOK PROVIDERS (ITUNES DE + OPEN LIBRARY)
    // ========================================================================

    fn fetch_itunes_audiobook(
        &self,
        media_id: &str,
        title: &str,
        author: Option<&str>,
    ) -> Option<FetchedMetadata> {
        let mut terms = Vec::new();
        if let Some(a) = author {
            terms.push(format!("{a} {title}"));
        }
        terms.push(title.to_string());
        for base in query_variants(title) {
            if !terms.contains(&base) {
                terms.push(base);
            }
        }

        for term in terms {
            let resp: Value = match self
                .client
                .get("https://itunes.apple.com/search")
                .query(&[
                    ("term", term.as_str()),
                    ("media", "audiobook"),
                    ("country", "DE"),
                    ("limit", "6"),
                ])
                .send()
                .ok()
                .and_then(|r| r.json().ok())
            {
                Some(v) => v,
                None => continue,
            };
            let Some(results) = resp.get("results").and_then(Value::as_array) else {
                continue;
            };
            let best = results.iter().find(|r| {
                let cname = r
                    .get("collectionName")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let aname = r.get("artistName").and_then(Value::as_str).unwrap_or("");
                let t_ok = title_similarity(title, cname) >= 0.35;
                let a_ok = author
                    .map(|a| artist_similarity(a, aname) >= 0.40 || title_similarity(&term, cname) >= 0.35)
                    .unwrap_or(true);
                t_ok && a_ok
            });
            let Some(chosen) = best else {
                continue;
            };
            let art_url = chosen
                .get("artworkUrl100")
                .and_then(Value::as_str)
                .map(|u| u.replace("100x100bb", "600x600bb"));
            let poster_path = art_url
                .as_deref()
                .and_then(|u| self.download_image(media_id, "poster", u));
            if poster_path.is_none() {
                continue;
            }
            let overview = chosen
                .get("description")
                .and_then(Value::as_str)
                .map(strip_html)
                .filter(|s| !s.is_empty());
            let release_year =
                parse_year_prefix(chosen.get("releaseDate").and_then(Value::as_str));
            let genres = chosen
                .get("primaryGenreName")
                .and_then(Value::as_str)
                .map(|g| vec![g.to_string()])
                .unwrap_or_default();
            info!(title = %title, "Cached Audiobook cover from iTunes DE");
            return Some(FetchedMetadata {
                source: "itunes_de_cache".into(),
                poster_path,
                backdrop_path: None,
                logo_path: None,
                overview,
                release_year,
                genres,
            });
        }
        None
    }

    fn fetch_itunes_ebook(
        &self,
        media_id: &str,
        title: &str,
        author: Option<&str>,
    ) -> Option<FetchedMetadata> {
        let mut terms = Vec::new();
        if let Some(a) = author {
            terms.push(format!("{title} {a}"));
        }
        terms.push(title.to_string());

        for term in terms {
            let resp: Value = match self
                .client
                .get("https://itunes.apple.com/search")
                .query(&[
                    ("term", term.as_str()),
                    ("media", "ebook"),
                    ("country", "DE"),
                    ("limit", "6"),
                ])
                .send()
                .ok()
                .and_then(|r| r.json().ok())
            {
                Some(v) => v,
                None => continue,
            };
            let Some(results) = resp.get("results").and_then(Value::as_array) else {
                continue;
            };
            let best = results.iter().find(|r| {
                let bname = r.get("trackName").and_then(Value::as_str).unwrap_or("");
                title_similarity(title, bname) >= 0.40
            });
            let Some(chosen) = best else {
                continue;
            };
            let art_url = chosen
                .get("artworkUrl100")
                .and_then(Value::as_str)
                .map(|u| u.replace("100x100bb", "600x900bb"));
            let poster_path = art_url
                .as_deref()
                .and_then(|u| self.download_image(media_id, "poster", u));
            if poster_path.is_none() {
                continue;
            }
            let overview = chosen
                .get("description")
                .and_then(Value::as_str)
                .map(strip_html)
                .filter(|s| !s.is_empty());
            let release_year =
                parse_year_prefix(chosen.get("releaseDate").and_then(Value::as_str));
            let genres = extract_string_array(chosen.get("genres"));
            info!(title = %title, "Cached Book cover from iTunes DE eBooks");
            return Some(FetchedMetadata {
                source: "itunes_de_cache".into(),
                poster_path,
                backdrop_path: None,
                logo_path: None,
                overview,
                release_year,
                genres,
            });
        }
        None
    }

    fn fetch_openlibrary(
        &self,
        media_id: &str,
        title: &str,
        author: Option<&str>,
    ) -> Option<FetchedMetadata> {
        let mut params = vec![("title", title.to_string()), ("limit", "5".to_string())];
        if let Some(a) = author {
            params.push(("author", a.to_string()));
        }
        let resp: Value = self
            .client
            .get("https://openlibrary.org/search.json")
            .query(&params)
            .send()
            .ok()?
            .json()
            .ok()?;
        let docs = resp.get("docs")?.as_array()?;
        for doc in docs {
            let btitle = doc.get("title").and_then(Value::as_str).unwrap_or("");
            if title_similarity(title, btitle) < 0.35 {
                continue;
            }
            let Some(cover_i) = doc.get("cover_i").and_then(Value::as_i64) else {
                continue;
            };
            let url = format!("https://covers.openlibrary.org/b/id/{cover_i}-L.jpg");
            if let Some(poster_path) = self.download_image(media_id, "poster", &url) {
                let release_year = doc.get("first_publish_year").and_then(Value::as_i64);
                info!(title = %title, "Cached Book cover from Open Library");
                return Some(FetchedMetadata {
                    source: "openlibrary_cache".into(),
                    poster_path: Some(poster_path),
                    backdrop_path: None,
                    logo_path: None,
                    overview: None,
                    release_year,
                    genres: Vec::new(),
                });
            }
        }
        None
    }

    // ========================================================================
    // HTTP & VERIFIED IMAGE STORAGE HELPERS
    // ========================================================================

    fn get_json(&self, url: &str) -> Option<Value> {
        if !is_allowed_metadata_url(url) {
            return None;
        }
        let resp = self.client.get(url).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json().ok()
    }

    fn download_verified_bytes(&self, url: &str) -> Option<Vec<u8>> {
        if !is_allowed_metadata_url(url) {
            debug!(url = %url, "Blocked download from non-allowlisted metadata host");
            return None;
        }
        let resp = self.client.get(url).send().ok()?;
        if !resp.status().is_success() {
            return None;
        }
        if let Some(cl) = resp.content_length() {
            if cl > MAX_IMAGE_DOWNLOAD_BYTES {
                return None;
            }
        }
        // Bounded streaming read prevents memory-exhaustion from chunked or malicious responses
        let mut bytes = Vec::with_capacity(64 * 1024);
        resp.take(MAX_IMAGE_DOWNLOAD_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() < 1024 || (bytes.len() as u64) > MAX_IMAGE_DOWNLOAD_BYTES {
            return None;
        }
        // Reject non-image payloads (e.g. HTML 404/rate-limit pages!)
        detect_image_ext(&bytes)?;
        Some(bytes)
    }

    fn download_image(&self, media_id: &str, suffix: &str, url: &str) -> Option<PathBuf> {
        let bytes = self.download_verified_bytes(url)?;
        let ext = detect_image_ext(&bytes).unwrap_or("jpg");
        self.save_bytes(media_id, suffix, ext, &bytes)
    }

    fn save_bytes(&self, media_id: &str, suffix: &str, ext: &str, bytes: &[u8]) -> Option<PathBuf> {
        // Keep transparent logos untouched; compress oversized posters/backdrops cleanly to save SSD I/O!
        if suffix != "logo" {
            let max_dim: u32 = if suffix == "backdrop" { 1920 } else { 1000 };
            if bytes.len() > 260_000 {
                if let Some(compact_jpg) = compact_image_to_jpeg(bytes, max_dim, 85) {
                    if compact_jpg.len() < bytes.len() {
                        let dst = self.posters_dir.join(format!("{media_id}_{suffix}.jpg"));
                        std::fs::write(&dst, &compact_jpg).ok()?;
                        debug!(
                            dst = %dst.display(),
                            orig_bytes = bytes.len(),
                            bytes = compact_jpg.len(),
                            "Saved compacted JPEG cover art to local SSD cache"
                        );
                        return Some(dst);
                    }
                }
            }
        }
        let norm_ext = match ext.to_ascii_lowercase().as_str() {
            "png" => "png",
            "webp" => "webp",
            _ => "jpg",
        };
        let dst = self
            .posters_dir
            .join(format!("{media_id}_{suffix}.{norm_ext}"));
        std::fs::write(&dst, bytes).ok()?;
        debug!(dst = %dst.display(), bytes = bytes.len(), "Saved cover art to local SSD cache");
        Some(dst)
    }
}

fn compact_image_to_jpeg(bytes: &[u8], max_dim: u32, quality: u8) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let resized = if img.width() > max_dim || img.height() > max_dim {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgb = resized.to_rgb8();
    let mut out = Vec::with_capacity(96 * 1024);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    encoder.encode_image(&rgb).ok()?;
    Some(out)
}

/// Strict SSRF allowlist for outbound metadata/artwork requests (HTTPS only, known public providers/CDNs).
pub fn is_allowed_metadata_url(raw: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if parsed.port().is_some_and(|p| p != 443) {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".local") || h.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    const EXACT: &[&str] = &[
        "v3-cinemeta.strem.io",
        "images.metahub.space",
        "graphql.anilist.co",
        "s4.anilist.co",
        "api.tvmaze.com",
        "static.tvmaze.com",
        "api.deezer.com",
        "e-cdns-images.dzcdn.net",
        "cdn-images.dzcdn.net",
        "itunes.apple.com",
        "musicbrainz.org",
        "coverartarchive.org",
        "openlibrary.org",
        "covers.openlibrary.org",
    ];
    if EXACT.contains(&h.as_str()) {
        return true;
    }
    const SUFFIXES: &[&str] = &[
        ".mzstatic.com",
        ".dzcdn.net",
        ".anilist.co",
        ".archive.org",
        ".tvmaze.com",
        ".metahub.space",
        ".googleusercontent.com",
        ".media-amazon.com",
        ".tmdb.org",
    ];
    SUFFIXES.iter().any(|s| h.ends_with(s))
}

fn is_valid_imdb_id(s: &str) -> bool {
    s.starts_with("tt")
        && (6..=14).contains(&s.len())
        && s[2..].bytes().all(|b| b.is_ascii_digit())
}

fn is_valid_uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
}

// ============================================================================
// LOCAL FOLDER ARTWORK SCANNING
// ============================================================================

fn find_local_folder_cover(file_path: &Path, video_mode: bool) -> Option<PathBuf> {
    let dir = file_path.parent()?;
    let candidates: &[&str] = if video_mode {
        &[
            "poster.jpg",
            "poster.png",
            "poster.webp",
            "folder.jpg",
            "folder.png",
            "cover.jpg",
            "cover.png",
            "show.jpg",
            "movie.jpg",
        ]
    } else {
        &[
            "cover.jpg",
            "cover.png",
            "folder.jpg",
            "folder.png",
            "front.jpg",
            "front.png",
            "album.jpg",
            "album.png",
            "artwork.jpg",
        ]
    };

    // Check file's immediate directory and parent directory (e.g. `CD 1/01.mp3` -> `../cover.jpg` or `S01/S01E01.mkv` -> `../poster.jpg`)
    let mut dirs = vec![dir];
    if let Some(parent) = dir.parent() {
        let dir_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if dir_name.starts_with("cd")
            || dir_name.starts_with("disc")
            || dir_name.starts_with("s0")
            || dir_name.starts_with("s1")
            || dir_name.starts_with("staffel")
            || dir_name.starts_with("season")
        {
            dirs.push(parent);
        }
    }

    for d in dirs {
        let Ok(entries) = std::fs::read_dir(d) else {
            continue;
        };
        let files: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.is_file() {
                    let name = p.file_name()?.to_str()?.to_ascii_lowercase();
                    Some((name, p))
                } else {
                    None
                }
            })
            .collect();
        for want in candidates {
            if let Some((_, p)) = files.iter().find(|(n, _)| n == want) {
                return Some(p.clone());
            }
        }
    }
    None
}

fn find_local_backdrop(file_path: &Path) -> Option<PathBuf> {
    let dir = file_path.parent()?;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    for e in entries.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let lower = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "backdrop.jpg" | "backdrop.png" | "fanart.jpg" | "fanart.png" | "background.jpg"
        ) {
            return Some(p);
        }
    }
    None
}

// ============================================================================
// TITLE CLEANING, ALIASING & SIMILARITY SCORING
// ============================================================================

pub fn clean_search_title(raw: &str) -> String {
    static RE_LEAD_NUM: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKETS: OnceLock<Regex> = OnceLock::new();
    static RE_SCENE: OnceLock<Regex> = OnceLock::new();
    static RE_YEAR_TAIL: OnceLock<Regex> = OnceLock::new();

    let mut s = raw.trim().replace('_', " ");

    // Strip leading path slash or index prefix like "/Edie Kiglatuk 02 - ..." or "1 - Harry Potter..." or "0001 - ..."
    let re_lead_num = RE_LEAD_NUM.get_or_init(|| Regex::new(r"^\s*/?\s*\d{1,4}\s*[-–.)]\s+").unwrap());
    s = re_lead_num.replace(&s, "").to_string();
    s = s.trim_start_matches('/').to_string();

    // Strip bracketed language/edition tags e.g. "(German Edition)", "(Uncut)", "[DE]", "[1080p]"
    let re_brackets = RE_BRACKETS.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[](?:de|en|ger|german|eng|sub|dub|omu|ona|ova|uncut|extended|remastered|director'?s?\s*cut|special\s*edition|german\s*edition|hd|uhd|4k|1080p|720p|480p|bluray|bdrip|dvdrip|webrip|hdtv|x264|x265|hevc)[^\)\]]*[\)\]]",
        )
        .unwrap()
    });
    s = re_brackets.replace_all(&s, " ").to_string();

    // Strip trailing scene tags e.g. "-CD-2016-jUNI", "-STARS", "1080p x264"
    let re_scene = RE_SCENE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:[-.\s]+(?:cd|2cd|3cd|dvd|bdrip|dvdrip|webrip|bluray|german|dl|proper|repack|uncut|x264|x265|hevc|1080p|720p|480p|anime))+(?:[-.\s]+\d{4})?(?:[-.\s]+[a-z0-9]{2,10})?$",
        )
        .unwrap()
    });
    s = re_scene.replace(&s, " ").to_string();

    // Strip trailing standalone year in parentheses or bare year (only if something remains before it)
    let re_year_tail = RE_YEAR_TAIL
        .get_or_init(|| Regex::new(r"\s*[\(\[]?(?:19\d{2}|20[0-3]\d)[\)\]]?\s*$").unwrap());
    let without_year = re_year_tail.replace(&s, "").trim().to_string();
    if without_year.len() >= 2 {
        s = without_year;
    }

    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn query_variants(cleaned: &str) -> Vec<String> {
    let mut out = vec![cleaned.to_string()];
    // If title has a German subtitle like "Altered Carbon - Das Unsterblichkeitsprogramm" or "A: B",
    // also try the base title before " - " / ": " when it has >= 3 chars!
    for sep in [" - ", ": ", " – "] {
        if let Some((left, _)) = cleaned.split_once(sep) {
            let left_trim = left.trim();
            if left_trim.len() >= 3 && !out.iter().any(|x| x.eq_ignore_ascii_case(left_trim)) {
                out.push(left_trim.to_string());
            }
        }
    }
    out
}

fn anime_alias(title: &str) -> Option<&'static str> {
    let norm = normalize_tokens(title).join(" ");
    match norm.as_str() {
        "gto" => Some("Great Teacher Onizuka"),
        "dbz" | "dragonball z" => Some("Dragon Ball Z"),
        "dragonball" => Some("Dragon Ball"),
        "dragonball gt" => Some("Dragon Ball GT"),
        "dragonball super" => Some("Dragon Ball Super"),
        "nge" => Some("Neon Genesis Evangelion"),
        "fma" => Some("Fullmetal Alchemist"),
        "fmab" => Some("Fullmetal Alchemist Brotherhood"),
        "hxh" => Some("Hunter x Hunter"),
        "shinchan" | "shin chan" => Some("Crayon Shin-chan"),
        "aot" => Some("Attack on Titan"),
        "sao" => Some("Sword Art Online"),
        "opm" => Some("One Punch Man"),
        "jjba" => Some("JoJo's Bizarre Adventure"),
        "wolfs rain" => Some("Wolf's Rain"),
        _ => None,
    }
}

fn clean_artist_name(raw: &str) -> String {
    static RE_FEAT: OnceLock<Regex> = OnceLock::new();
    let s = raw.trim().replace('_', " ");
    let re_feat = RE_FEAT
        .get_or_init(|| Regex::new(r"(?i)\s+(?:feat\.?|ft\.?|featuring|vs\.?)\s+.*$").unwrap());
    let stripped = re_feat.replace(&s, "").trim().to_string();
    let best = if stripped.len() >= 2 { stripped } else { s };
    best.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_music_label(raw: &str) -> String {
    static RE_TRACK_NUM: OnceLock<Regex> = OnceLock::new();
    static RE_PARENS: OnceLock<Regex> = OnceLock::new();
    let mut s = raw.trim().replace('_', " ");
    let re_track_num = RE_TRACK_NUM.get_or_init(|| Regex::new(r"^\s*\d{1,3}\s*[-–.)]\s+").unwrap());
    s = re_track_num.replace(&s, "").to_string();
    let re_parens = RE_PARENS.get_or_init(|| {
        Regex::new(
            r"(?i)\s*[\(\[](?:radio\s*edit|movie\s*edit|extended|remix|mix|club\s*mix|original|hq|hd|official|audio|video|lyrics|live|remaster(?:ed)?|explicit|clean|feat\.?[^\)\]]*)[^\)\]]*[\)\]]",
        )
        .unwrap()
    });
    s = re_parens.replace_all(&s, " ").to_string();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_author_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_start_matches('!').trim();
    // Convert "Zygar, Achim" -> "Achim Zygar"
    if let Some((last, first)) = trimmed.split_once(',') {
        let f = first.trim();
        let l = last.trim();
        if !f.is_empty() && !l.is_empty() {
            return format!("{f} {l}");
        }
    }
    trimmed.to_string()
}

fn is_generic_album_name(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "unknown" | "unknown album" | "misc" | "singles" | "musik" | "music" | "mp3" | "various" | "tracks"
    )
}

fn is_junk_music_result(title: &str, artist: &str) -> bool {
    let combined = format!("{} {}", title.to_ascii_lowercase(), artist.to_ascii_lowercase());
    const JUNK: &[&str] = &[
        "karaoke",
        "as made famous",
        "in the style of",
        "tribute to",
        "ringtone",
        "lullaby",
        "8-bit",
        "midi ",
        "backing track",
        "originally performed by",
        "cover version",
    ];
    JUNK.iter().any(|k| combined.contains(k))
}

fn pick_deezer_cover(obj: &Value) -> Option<String> {
    obj.get("cover_xl")
        .or_else(|| obj.get("cover_big"))
        .or_else(|| obj.get("cover_medium"))
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty() && !u.contains("/cover//"))
        .map(String::from)
}

fn normalize_tokens(s: &str) -> Vec<String> {
    const STOP: &[&str] = &["the", "a", "an", "der", "die", "das", "ein", "eine", "and", "und"];
    let pre = s.replace('×', " x ");
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in pre.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            if !STOP.contains(&cur.as_str()) {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if !cur.is_empty() && !STOP.contains(&cur.as_str()) {
        out.push(cur);
    }
    if out.is_empty() {
        // Keep stopwords if the title consists purely of them (e.g., "The")
        let fallback: String = s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        if !fallback.is_empty() {
            out.push(fallback);
        }
    }
    out
}

pub fn title_similarity(a: &str, b: &str) -> f64 {
    let ta = normalize_tokens(a);
    let tb = normalize_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let sa_joined = ta.join("");
    let sb_joined = tb.join("");
    if sa_joined == sb_joined {
        return 1.0;
    }

    let set_a: HashSet<&str> = ta.iter().map(String::as_str).collect();
    let set_b: HashSet<&str> = tb.iter().map(String::as_str).collect();
    let inter = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    let jaccard = if union > 0.0 { inter / union } else { 0.0 };

    // Bonus if one title cleanly contains all tokens of the shorter title
    let min_len = set_a.len().min(set_b.len()) as f64;
    let containment = if min_len > 0.0 { inter / min_len } else { 0.0 };
    let substr_bonus = if sa_joined.len() >= 4
        && sb_joined.len() >= 4
        && (sa_joined.contains(&sb_joined) || sb_joined.contains(&sa_joined))
    {
        0.15
    } else {
        0.0
    };

    (jaccard * 0.65 + containment * 0.35 + substr_bonus).min(1.0)
}

fn artist_similarity(wanted: &str, candidate: &str) -> f64 {
    let wa = clean_artist_name(wanted);
    let ca = clean_artist_name(candidate);
    title_similarity(&wa, &ca)
}

fn parse_year_prefix(raw: Option<&str>) -> Option<i64> {
    raw.and_then(|s| s.get(0..4))
        .and_then(|y| y.parse::<i64>().ok())
        .filter(|y| (1900..=2035).contains(y))
}

fn extract_string_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn url_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

fn strip_html(raw: &str) -> String {
    static RE_TAGS: OnceLock<Regex> = OnceLock::new();
    let re = RE_TAGS.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    re.replace_all(raw, " ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_numbered_german_titles_without_dropping_title() {
        assert_eq!(
            clean_search_title("1 - Harry Potter und der Stein der Weisen"),
            "Harry Potter und der Stein der Weisen"
        );
        assert_eq!(
            clean_search_title("The Addams Family 1964"),
            "The Addams Family"
        );
        assert_eq!(
            clean_search_title("Volker Pispers-...bis neulich-Der letzte Abend-CD-2016-jUNI"),
            "Volker Pispers-...bis neulich-Der letzte Abend"
        );
        assert_eq!(
            clean_search_title("/Edie Kiglatuk 02 - Zeichen im Schnee"),
            "Edie Kiglatuk 02 - Zeichen im Schnee"
        );
    }

    #[test]
    fn normalizes_author_and_rejects_karaoke_music_results() {
        assert_eq!(normalize_author_name("Zygar, Achim"), "Achim Zygar");
        assert_eq!(normalize_author_name("!Ellis, Bret Easton"), "Bret Easton Ellis");
        assert!(is_junk_music_result("Dreamin' (Karaoke-Version)", "As Made Famous By Johnny Burnette"));
        assert!(!is_junk_music_result("Living On Video (Ratty-Mix)", "Ratty"));
    }

    #[test]
    fn rejects_unrelated_anime_match_and_resolves_aliases() {
        assert_eq!(anime_alias("GTO"), Some("Great Teacher Onizuka"));
        assert_eq!(anime_alias("ShinChan"), Some("Crayon Shin-chan"));
        assert!(title_similarity("Asterix bei den Briten", "Attack on Titan") < 0.20);
        assert!(title_similarity("Hunter x Hunter", "HUNTER×HUNTER") >= 0.70);
    }

    #[test]
    fn ssrf_allowlist_blocks_private_and_arbitrary_hosts() {
        assert!(is_allowed_metadata_url("https://images.metahub.space/poster/medium/tt0111161/img"));
        assert!(is_allowed_metadata_url("https://is1-ssl.mzstatic.com/image/thumb/foo.jpg"));
        assert!(!is_allowed_metadata_url("http://images.metahub.space/poster/medium/tt0111161/img"));
        assert!(!is_allowed_metadata_url("https://127.0.0.1/admin"));
        assert!(!is_allowed_metadata_url("https://169.254.169.254/latest/meta-data/"));
        assert!(!is_allowed_metadata_url("https://evil.example/cover.jpg"));
    }
}
