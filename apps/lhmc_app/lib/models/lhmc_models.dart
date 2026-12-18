class ProfileRecord {
  final String id;
  final String name;
  final String avatarKey;
  final String avatarColor;
  final bool isGroup;
  final bool isKids;

  ProfileRecord({
    required this.id,
    required this.name,
    required this.avatarKey,
    required this.avatarColor,
    required this.isGroup,
    required this.isKids,
  });

  factory ProfileRecord.fromJson(Map<String, dynamic> j) => ProfileRecord(
        id: j['id'] as String,
        name: j['name'] as String,
        avatarKey: j['avatar_key'] as String? ?? '🎬',
        avatarColor: j['avatar_color'] as String? ?? '#e50914',
        isGroup: j['is_group'] == true,
        isKids: j['is_kids'] == true,
      );
}

class LinkedWatchlistShelf {
  final String profileId;
  final String profileName;
  final String avatarKey;
  final List<MediaItemSummary> items;

  LinkedWatchlistShelf({
    required this.profileId,
    required this.profileName,
    required this.avatarKey,
    required this.items,
  });

  factory LinkedWatchlistShelf.fromJson(Map<String, dynamic> j) => LinkedWatchlistShelf(
        profileId: j['profile_id'] as String,
        profileName: j['profile_name'] as String,
        avatarKey: j['avatar_key'] as String? ?? '👥',
        items: ((j['items'] as List?) ?? [])
            .map((e) => MediaItemSummary.fromJson(e as Map<String, dynamic>))
            .toList(),
      );
}

class UserRating {
  final String mediaItemId;
  final double? score10;
  final bool isFavorite;
  final bool isMasterpiece;
  final String? notes;

  UserRating({
    required this.mediaItemId,
    this.score10,
    required this.isFavorite,
    required this.isMasterpiece,
    this.notes,
  });

  factory UserRating.fromJson(Map<String, dynamic> j) => UserRating(
        mediaItemId: j['media_item_id'] as String,
        score10: (j['score_10'] as num?)?.toDouble(),
        isFavorite: j['is_favorite'] == true,
        isMasterpiece: j['is_masterpiece'] == true,
        notes: j['notes'] as String?,
      );
}

class WatchProgress {
  final String contentHash;
  final int positionMs;
  final int durationMs;
  final bool completed;
  final double? progressPercent;

  WatchProgress({
    required this.contentHash,
    required this.positionMs,
    required this.durationMs,
    required this.completed,
    this.progressPercent,
  });

  factory WatchProgress.fromJson(Map<String, dynamic> j) => WatchProgress(
        contentHash: j['content_hash'] as String,
        positionMs: (j['position_ms'] as num?)?.toInt() ?? 0,
        durationMs: (j['duration_ms'] as num?)?.toInt() ?? 0,
        completed: j['completed'] == true,
        progressPercent: (j['progress_percent'] as num?)?.toDouble(),
      );

  double get ratio {
    if (progressPercent != null) return (progressPercent! / 100.0).clamp(0.0, 1.0);
    if (durationMs <= 0) return 0.0;
    return (positionMs / durationMs).clamp(0.0, 1.0);
  }
}

class MediaItemSummary {
  final String id;
  final String kind;
  final String title;
  final String? artistOrAuthor;
  final String? collectionName;
  final int? releaseYear;
  final String? overview;
  final List<String> genres;
  final bool hasOnlineFiles;
  final int fileCount;
  final int episodeCount;
  final String? primaryFileId;
  final UserRating? rating;
  final WatchProgress? latestProgress;
  final bool inMyWatchlist;

  MediaItemSummary({
    required this.id,
    required this.kind,
    required this.title,
    this.artistOrAuthor,
    this.collectionName,
    this.releaseYear,
    this.overview,
    required this.genres,
    required this.hasOnlineFiles,
    required this.fileCount,
    required this.episodeCount,
    this.primaryFileId,
    this.rating,
    this.latestProgress,
    this.inMyWatchlist = false,
  });

  factory MediaItemSummary.fromJson(Map<String, dynamic> j) => MediaItemSummary(
        id: j['id'] as String,
        kind: j['kind'] as String,
        title: j['title'] as String,
        artistOrAuthor: j['artist_or_author'] as String?,
        collectionName: j['collection_name'] as String?,
        releaseYear: (j['release_year'] as num?)?.toInt(),
        overview: j['overview'] as String?,
        genres: ((j['genres'] as List?) ?? []).map((e) => e.toString()).toList(),
        hasOnlineFiles: j['has_online_files'] != false,
        fileCount: (j['file_count'] as num?)?.toInt() ?? 0,
        episodeCount: (j['episode_count'] as num?)?.toInt() ?? 0,
        primaryFileId: j['primary_file_id'] as String?,
        rating: j['rating'] != null ? UserRating.fromJson(j['rating'] as Map<String, dynamic>) : null,
        latestProgress: j['latest_progress'] != null
            ? WatchProgress.fromJson(j['latest_progress'] as Map<String, dynamic>)
            : null,
        inMyWatchlist: j['in_my_watchlist'] == true,
      );
}

class MediaFileRecord {
  final String id;
  final String fileName;
  final String extension;
  final int sizeBytes;
  final String contentHash;
  final String availability;
  final String mediaRole;
  final String? companionPreviewPath;
  final String? resolutionLabel;

  MediaFileRecord({
    required this.id,
    required this.fileName,
    required this.extension,
    required this.sizeBytes,
    required this.contentHash,
    required this.availability,
    required this.mediaRole,
    this.companionPreviewPath,
    this.resolutionLabel,
  });

  factory MediaFileRecord.fromJson(Map<String, dynamic> j) => MediaFileRecord(
        id: j['id'] as String,
        fileName: j['file_name'] as String,
        extension: j['extension'] as String,
        sizeBytes: (j['size_bytes'] as num?)?.toInt() ?? 0,
        contentHash: j['content_hash'] as String,
        availability: j['availability'] as String? ?? 'online',
        mediaRole: j['media_role'] as String? ?? 'primary',
        companionPreviewPath: j['companion_preview_path'] as String?,
        resolutionLabel: j['resolution_label'] as String?,
      );
}

class EpisodeDetail {
  final String id;
  final int seasonNumber;
  final int episodeNumber;
  final String? title;
  final List<MediaFileRecord> files;
  final WatchProgress? progress;

  EpisodeDetail({
    required this.id,
    required this.seasonNumber,
    required this.episodeNumber,
    this.title,
    required this.files,
    this.progress,
  });

  factory EpisodeDetail.fromJson(Map<String, dynamic> j) => EpisodeDetail(
        id: j['id'] as String,
        seasonNumber: (j['season_number'] as num?)?.toInt() ?? 1,
        episodeNumber: (j['episode_number'] as num?)?.toInt() ?? 1,
        title: j['title'] as String?,
        files: ((j['files'] as List?) ?? [])
            .map((e) => MediaFileRecord.fromJson(e as Map<String, dynamic>))
            .toList(),
        progress: j['progress'] != null
            ? WatchProgress.fromJson(j['progress'] as Map<String, dynamic>)
            : null,
      );
}

class SeasonDetail {
  final String id;
  final int seasonNumber;
  final String? title;
  final List<EpisodeDetail> episodes;

  SeasonDetail({
    required this.id,
    required this.seasonNumber,
    this.title,
    required this.episodes,
  });

  factory SeasonDetail.fromJson(Map<String, dynamic> j) => SeasonDetail(
        id: j['id'] as String,
        seasonNumber: (j['season_number'] as num?)?.toInt() ?? 1,
        title: j['title'] as String?,
        episodes: ((j['episodes'] as List?) ?? [])
            .map((e) => EpisodeDetail.fromJson(e as Map<String, dynamic>))
            .toList(),
      );
}

class MediaItemDetail {
  final MediaItemSummary item;
  final List<String> tags;
  final List<MediaFileRecord> files;
  final List<SeasonDetail> seasons;

  MediaItemDetail({
    required this.item,
    required this.tags,
    required this.files,
    required this.seasons,
  });

  factory MediaItemDetail.fromJson(Map<String, dynamic> j) => MediaItemDetail(
        item: MediaItemSummary.fromJson(j['item'] as Map<String, dynamic>),
        tags: ((j['tags'] as List?) ?? []).map((e) => e.toString()).toList(),
        files: ((j['files'] as List?) ?? [])
            .map((e) => MediaFileRecord.fromJson(e as Map<String, dynamic>))
            .toList(),
        seasons: ((j['seasons'] as List?) ?? [])
            .map((e) => SeasonDetail.fromJson(e as Map<String, dynamic>))
            .toList(),
      );
}

class ContinueWatchingItem {
  final MediaItemSummary media;
  final int? seasonNumber;
  final int? episodeNumber;
  final WatchProgress progress;

  ContinueWatchingItem({
    required this.media,
    this.seasonNumber,
    this.episodeNumber,
    required this.progress,
  });

  factory ContinueWatchingItem.fromJson(Map<String, dynamic> j) => ContinueWatchingItem(
        media: MediaItemSummary.fromJson(j['media'] as Map<String, dynamic>),
        seasonNumber: (j['season_number'] as num?)?.toInt(),
        episodeNumber: (j['episode_number'] as num?)?.toInt(),
        progress: WatchProgress.fromJson(j['progress'] as Map<String, dynamic>),
      );
}

class HomeShelves {
  final ProfileRecord? activeProfile;
  final List<ContinueWatchingItem> continueWatching;
  final List<MediaItemSummary> myWatchlist;
  final List<LinkedWatchlistShelf> linkedWatchlists;
  final List<MediaItemSummary> recentlyAdded;
  final List<MediaItemSummary> topRated;
  final List<MediaItemSummary> movies;
  final List<MediaItemSummary> series;
  final List<MediaItemSummary> anime;
  final List<MediaItemSummary> music;
  final List<MediaItemSummary> musicVideos;
  final List<MediaItemSummary> books;
  final List<MediaItemSummary> audiobooks;
  final List<MediaItemSummary> photos;
  final List<MediaItemSummary> homeVideos;
  final List<MediaItemSummary> audioRecordings;

  HomeShelves({
    this.activeProfile,
    required this.continueWatching,
    required this.myWatchlist,
    required this.linkedWatchlists,
    required this.recentlyAdded,
    required this.topRated,
    required this.movies,
    required this.series,
    required this.anime,
    required this.music,
    required this.musicVideos,
    required this.books,
    required this.audiobooks,
    required this.photos,
    required this.homeVideos,
    required this.audioRecordings,
  });

  static List<MediaItemSummary> _list(dynamic v) =>
      ((v as List?) ?? []).map((e) => MediaItemSummary.fromJson(e as Map<String, dynamic>)).toList();

  factory HomeShelves.fromJson(Map<String, dynamic> j) => HomeShelves(
        activeProfile: j['active_profile'] != null
            ? ProfileRecord.fromJson(j['active_profile'] as Map<String, dynamic>)
            : null,
        continueWatching: ((j['continue_watching'] as List?) ?? [])
            .map((e) => ContinueWatchingItem.fromJson(e as Map<String, dynamic>))
            .toList(),
        myWatchlist: _list(j['my_watchlist']),
        linkedWatchlists: ((j['linked_watchlists'] as List?) ?? [])
            .map((e) => LinkedWatchlistShelf.fromJson(e as Map<String, dynamic>))
            .toList(),
        recentlyAdded: _list(j['recently_added']),
        topRated: _list(j['top_rated']),
        movies: _list(j['movies']),
        series: _list(j['series']),
        anime: _list(j['anime']),
        music: _list(j['music']),
        musicVideos: _list(j['music_videos']),
        books: _list(j['books']),
        audiobooks: _list(j['audiobooks']),
        photos: _list(j['photos']),
        homeVideos: _list(j['home_videos']),
        audioRecordings: _list(j['audio_recordings']),
      );
}

class PlaybackSession {
  final String mediaFileId;
  final String contentHash;
  final String streamUrl;
  final String mode;
  final String reason;
  final int resumePositionMs;
  final int? durationMs;

  PlaybackSession({
    required this.mediaFileId,
    required this.contentHash,
    required this.streamUrl,
    required this.mode,
    required this.reason,
    required this.resumePositionMs,
    this.durationMs,
  });

  factory PlaybackSession.fromJson(Map<String, dynamic> j) {
    final dec = (j['decision'] as Map<String, dynamic>?) ?? {};
    return PlaybackSession(
      mediaFileId: j['media_file_id'] as String,
      contentHash: j['content_hash'] as String,
      streamUrl: j['stream_url'] as String,
      mode: dec['mode'] as String? ?? 'direct_play',
      reason: dec['reason'] as String? ?? 'Direct Play',
      resumePositionMs: (j['resume_position_ms'] as num?)?.toInt() ?? 0,
      durationMs: (j['duration_ms'] as num?)?.toInt(),
    );
  }
}
