import {
  ParentalBlockedError,
  type ArtworkJobStatus,
  type AudioEmbedSummary,
  type BookGroupDetail,
  type CreateProfileInput,
  type EpubChapterContent,
  type EpubReaderManifest,
  type FranchiseDetail,
  type FranchiseSummary,
  type GenreCount,
  type GroupedBookCatalogResponse,
  type HomeShelves,
  type KidsParentalStatus,
  type LibraryStats,
  type LiveSourceScanProgress,
  type MediaItemDetail,
  type MediaItemSummary,
  type MediaSegment,
  type MediaSegmentInput,
  type MemberRatingInput,
  type MetadataStatusResponse,
  type MusicAlbumSummary,
  type MusicTagIndexResponse,
  type PairingInfo,
  type ParentalPinState,
  type PlaybackSessionResponse,
  type PlaylistSummary,
  type ProfilePlaylistsResponse,
  type ProfileRecord,
  type ServerCapabilities,
  type SingleFetchResult,
  type StorageSource,
  type TrackPreferences,
  type UpdateProfileInput,
  type UserRating,
  type VideoAnalysisRecord,
  type WatchProgressRecord,
} from './types';

const DEVICE_ID_KEY = 'lhmc_device_id';
const PROFILE_ID_KEY = 'lhmc_profile_id';
const ASK_PROFILE_KEY = 'lhmc_ask_profile_on_start';
const PARENT_TOKEN_KEY = 'lhmc_parent_token';

export function getParentToken(): string | null {
  try {
    return sessionStorage.getItem(PARENT_TOKEN_KEY);
  } catch {
    return null;
  }
}

export function setParentToken(token: string | null): void {
  try {
    if (token) sessionStorage.setItem(PARENT_TOKEN_KEY, token);
    else sessionStorage.removeItem(PARENT_TOKEN_KEY);
  } catch {
    // ignore storage errors
  }
}

export function getLocalDeviceId(): string {
  let id = localStorage.getItem(DEVICE_ID_KEY);
  if (!id) {
    id = `web-${crypto.randomUUID ? crypto.randomUUID() : Math.random().toString(36).slice(2)}`;
    localStorage.setItem(DEVICE_ID_KEY, id);
  }
  return id;
}

export function isAskProfileOnStartEnabled(): boolean {
  try {
    return localStorage.getItem(ASK_PROFILE_KEY) === '1';
  } catch {
    return false;
  }
}

export function setAskProfileOnStart(ask: boolean): void {
  try {
    if (ask) {
      localStorage.setItem(ASK_PROFILE_KEY, '1');
      localStorage.removeItem(PROFILE_ID_KEY);
    } else {
      localStorage.removeItem(ASK_PROFILE_KEY);
      const current = sessionStorage.getItem(PROFILE_ID_KEY);
      if (current) localStorage.setItem(PROFILE_ID_KEY, current);
    }
  } catch {
    // ignore storage errors
  }
}

export function hasSelectedProfileOnDevice(): boolean {
  try {
    if (sessionStorage.getItem(PROFILE_ID_KEY)) return true;
    if (isAskProfileOnStartEnabled()) return false;
    return Boolean(localStorage.getItem(PROFILE_ID_KEY));
  } catch {
    return false;
  }
}

export function getActiveProfileId(): string {
  try {
    return (
      sessionStorage.getItem(PROFILE_ID_KEY) ||
      localStorage.getItem(PROFILE_ID_KEY) ||
      'basti'
    );
  } catch {
    return 'basti';
  }
}

export function setActiveProfileId(profileId: string, remember?: boolean): void {
  try {
    sessionStorage.setItem(PROFILE_ID_KEY, profileId);
    if (remember === false) {
      localStorage.setItem(ASK_PROFILE_KEY, '1');
      localStorage.removeItem(PROFILE_ID_KEY);
    } else if (remember === true) {
      localStorage.removeItem(ASK_PROFILE_KEY);
      localStorage.setItem(PROFILE_ID_KEY, profileId);
    } else if (!isAskProfileOnStartEnabled()) {
      localStorage.setItem(PROFILE_ID_KEY, profileId);
    }
  } catch {
    // ignore storage errors
  }
}

export function detectClientPreset(): string {
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes('web0s') || ua.includes('webos')) {
    const chromeMatch = ua.match(/chrome\/(\d+)/);
    const chromeVer = chromeMatch ? Number(chromeMatch[1]) : 0;
    // webOS 4.5 (2019) runs Chrome ~53-68 (no AV1); webOS 23+ (2023+) runs Chrome 94+ (AV1)
    return chromeVer >= 87 ? 'webos_2023' : 'webos_2019';
  }
  if (ua.includes('tizen') || ua.includes('smart-tv') || ua.includes('smarttv')) {
    return 'smart_tv';
  }
  // All iOS / iPadOS browsers (including Chrome CriOS & Firefox FxiOS) use WebKit + native HLS!
  const isIos =
    /iphone|ipad|ipod/.test(ua) ||
    (ua.includes('macintosh') && (navigator.maxTouchPoints ?? 0) > 1);
  if (isIos) {
    return 'ios_safari';
  }
  // Android mobile browsers: prefer safe 8-bit H.264/VP9 + AAC/Opus capped at 12 Mbps so phones never buffer-stall
  if (ua.includes('android')) {
    return 'android_web';
  }
  if (ua.includes('safari') && !ua.includes('chrome') && !ua.includes('chromium')) {
    return 'web_safari';
  }
  return 'web_chrome';
}

async function requestJson<T>(url: string, init?: RequestInit): Promise<T> {
  const parentToken = getParentToken();
  const res = await fetch(url, {
    ...init,
    credentials: 'same-origin',
    headers: {
      'Content-Type': 'application/json',
      'X-LHMC-Profile': getActiveProfileId(),
      ...(parentToken ? { 'X-LHMC-Parent-Token': parentToken } : {}),
      ...(init?.headers ?? {}),
    },
  });
  const issuedToken = res.headers.get('x-lhmc-parent-token');
  if (issuedToken) {
    setParentToken(issuedToken);
  }
  if (!res.ok) {
    let msg = `${res.status} ${res.statusText}`;
    try {
      const err = (await res.json()) as {
        error?: string;
        parental_blocked?: boolean;
        parental_status?: KidsParentalStatus;
      };
      if (err?.parental_blocked && err.parental_status) {
        throw new ParentalBlockedError(
          err.error || 'Wiedergabe durch Kindersicherung gesperrt',
          err.parental_status,
        );
      }
      if (err?.error) msg = err.error;
    } catch (e) {
      if (e instanceof ParentalBlockedError) throw e;
      // ignore non-json error body
    }
    throw new Error(msg);
  }
  if (res.status === 204) {
    return undefined as unknown as T;
  }
  return (await res.json()) as T;
}

export const api = {
  // Profiles, Duo Linking & Parental Controls
  listProfiles: () => requestJson<ProfileRecord[]>('/api/v1/profiles'),
  createProfile: (body: CreateProfileInput) =>
    requestJson<ProfileRecord>('/api/v1/profiles', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  updateProfile: (id: string, body: UpdateProfileInput) =>
    requestJson<ProfileRecord>(`/api/v1/profiles/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(body),
    }),
  deleteProfile: (id: string) =>
    requestJson<void>(`/api/v1/profiles/${encodeURIComponent(id)}`, { method: 'DELETE' }),

  getParentalPinState: () => requestJson<ParentalPinState>('/api/v1/parental/pin-state'),
  setParentalPin: (pin: string, currentPin?: string) =>
    requestJson<ParentalPinState>('/api/v1/parental/pin', {
      method: 'PUT',
      body: JSON.stringify({ pin, current_pin: currentPin }),
    }),
  verifyParentalPin: async (pin: string) => {
    const res = await requestJson<{
      valid: boolean;
      state: ParentalPinState;
      parent_token?: string;
    }>('/api/v1/parental/verify-pin', {
      method: 'POST',
      body: JSON.stringify({ pin }),
    });
    if (res.valid && res.parent_token) {
      setParentToken(res.parent_token);
    }
    return res;
  },
  getParentalStatus: (profileId: string) =>
    requestJson<KidsParentalStatus>(
      `/api/v1/profiles/${encodeURIComponent(profileId)}/parental-status`,
    ),
  grantBonusTime: (profileId: string, bonusMinutes: number, pin?: string) =>
    requestJson<KidsParentalStatus>(
      `/api/v1/profiles/${encodeURIComponent(profileId)}/bonus-time`,
      {
        method: 'POST',
        body: JSON.stringify({ bonus_minutes: bonusMinutes, pin }),
      },
    ),
  setKidsItemRule: (profileId: string, mediaId: string, rule: 'allow' | 'block' | null) =>
    requestJson<void>(
      `/api/v1/profiles/${encodeURIComponent(profileId)}/kids-rule/${encodeURIComponent(mediaId)}`,
      {
        method: 'PUT',
        body: JSON.stringify({ rule }),
      },
    ),
  setKidsItemRulesBulk: (
    profileId: string,
    mediaItemIds: string[],
    rule: 'allow' | 'block' | null,
  ) =>
    requestJson<{ updated: number }>(
      `/api/v1/profiles/${encodeURIComponent(profileId)}/kids-rules/bulk`,
      {
        method: 'POST',
        body: JSON.stringify({ media_item_ids: mediaItemIds, rule }),
      },
    ),

  // Watchlists & Playlists
  listPlaylists: () => requestJson<ProfilePlaylistsResponse>('/api/v1/playlists'),
  createPlaylist: (name: string, profileId?: string) =>
    requestJson<PlaylistSummary>('/api/v1/playlists', {
      method: 'POST',
      body: JSON.stringify({ name, profile_id: profileId }),
    }),
  deletePlaylist: (id: string) =>
    requestJson<void>(`/api/v1/playlists/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  addPlaylistItem: (playlistId: string, mediaItemId: string, note?: string) =>
    requestJson<void>(`/api/v1/playlists/${encodeURIComponent(playlistId)}/items`, {
      method: 'POST',
      body: JSON.stringify({ media_item_id: mediaItemId, note }),
    }),
  removePlaylistItem: (playlistId: string, mediaItemId: string) =>
    requestJson<void>(
      `/api/v1/playlists/${encodeURIComponent(playlistId)}/items/${encodeURIComponent(mediaItemId)}`,
      { method: 'DELETE' },
    ),
  toggleWatchlist: (mediaItemId: string, profileId?: string) =>
    requestJson<{ profile_id: string; media_item_id: string; in_watchlist: boolean }>(
      `/api/v1/watchlist/${encodeURIComponent(mediaItemId)}/toggle`,
      {
        method: 'POST',
        body: JSON.stringify({ profile_id: profileId }),
      },
    ),

  // Crunchyroll-Style Franchises & Book Series / Author Grouping
  listFranchises: (kind?: string) => {
    const q = kind ? `?kind=${encodeURIComponent(kind)}` : '';
    return requestJson<FranchiseSummary[]>(`/api/v1/franchises${q}`);
  },
  getFranchiseDetail: (key: string) =>
    requestJson<FranchiseDetail>(`/api/v1/franchises/${encodeURIComponent(key)}`),

  getGroupedBooks: (params: {
    mode?: 'series' | 'author';
    q?: string;
    sort?: string;
    min_rating?: number;
    favorite_only?: boolean;
    include_offline?: boolean;
    limit?: number;
    offset?: number;
  }) => {
    const sp = new URLSearchParams();
    sp.set('mode', params.mode ?? 'series');
    if (params.q) sp.set('q', params.q);
    if (params.sort) sp.set('sort', params.sort);
    if (params.min_rating != null) sp.set('min_rating', String(params.min_rating));
    if (params.favorite_only) sp.set('favorite_only', 'true');
    if (params.include_offline === false) sp.set('include_offline', 'false');
    sp.set('limit', String(params.limit ?? 50000));
    if (params.offset) sp.set('offset', String(params.offset));
    return requestJson<GroupedBookCatalogResponse>(`/api/v1/books/grouped?${sp.toString()}`);
  },

  getBookGroupDetail: (
    mode: 'series' | 'author' | string,
    key: string,
    params?: { q?: string; limit?: number; offset?: number },
  ) => {
    const sp = new URLSearchParams();
    if (params?.q) sp.set('q', params.q);
    sp.set('limit', String(params?.limit ?? 10000));
    if (params?.offset) sp.set('offset', String(params.offset));
    return requestJson<BookGroupDetail>(
      `/api/v1/books/groups/${encodeURIComponent(mode)}/${encodeURIComponent(key)}?${sp.toString()}`,
    );
  },

  // Integrated In-Browser EPUB Reader
  getBookManifest: (fileId: string) =>
    requestJson<EpubReaderManifest>(`/api/v1/books/${encodeURIComponent(fileId)}/manifest`),
  getBookChapter: (fileId: string, index: number) =>
    requestJson<EpubChapterContent>(
      `/api/v1/books/${encodeURIComponent(fileId)}/chapter/${index}`,
    ),

  // Core Catalog & Server
  getHome: () => requestJson<HomeShelves>('/api/v1/home'),
  listGenres: (kind?: string) => {
    const q = kind ? `?kind=${encodeURIComponent(kind)}` : '';
    return requestJson<GenreCount[]>(`/api/v1/genres${q}`);
  },
  listMusicAlbums: (params?: { q?: string; genre?: string; sort?: string }) => {
    const sp = new URLSearchParams();
    if (params?.q) sp.set('q', params.q);
    if (params?.genre) sp.set('genre', params.genre);
    if (params?.sort) sp.set('sort', params.sort);
    const qs = sp.toString();
    return requestJson<MusicAlbumSummary[]>(`/api/v1/music/albums${qs ? `?${qs}` : ''}`);
  },
  triggerMusicTagIndex: () =>
    requestJson<MusicTagIndexResponse>('/api/v1/music/index-tags', { method: 'POST' }),
  getFileVideoAnalysis: (fileId: string) =>
    requestJson<VideoAnalysisRecord>(`/api/v1/media-files/${encodeURIComponent(fileId)}/analysis`),
  saveManualSegment: (fileId: string, body: MediaSegmentInput) =>
    requestJson<MediaSegment[]>(`/api/v1/media-files/${encodeURIComponent(fileId)}/segments`, {
      method: 'PUT',
      body: JSON.stringify(body),
    }),
  getStats: () => requestJson<LibraryStats>('/api/v1/stats'),
  getScanStatus: () => requestJson<LiveSourceScanProgress[]>('/api/v1/scan/status'),
  getServerInfo: () => requestJson<PairingInfo>('/api/v1/server/info'),
  getCapabilities: () => requestJson<ServerCapabilities>('/api/v1/server/capabilities'),

  queryMedia: (params: {
    kind?: string;
    q?: string;
    genre?: string;
    min_rating?: number;
    favorite_only?: boolean;
    include_offline?: boolean;
    sort?: string;
    limit?: number;
    offset?: number;
  }) => {
    const sp = new URLSearchParams();
    if (params.kind) sp.set('kind', params.kind);
    if (params.q) sp.set('q', params.q);
    if (params.genre) sp.set('genre', params.genre);
    if (params.min_rating != null) sp.set('min_rating', String(params.min_rating));
    if (params.favorite_only) sp.set('favorite_only', 'true');
    if (params.include_offline === false) sp.set('include_offline', 'false');
    if (params.sort) sp.set('sort', params.sort);
    sp.set('limit', String(params.limit ?? 50000));
    if (params.offset) sp.set('offset', String(params.offset));
    return requestJson<MediaItemSummary[]>(`/api/v1/media?${sp.toString()}`);
  },

  getMediaDetail: (id: string) =>
    requestJson<MediaItemDetail>(`/api/v1/media/${encodeURIComponent(id)}`),

  saveRating: (
    mediaId: string,
    body: {
      score_10: number | null;
      is_favorite: boolean;
      is_masterpiece: boolean;
      notes: string | null;
      tags?: string[];
      member_ratings?: MemberRatingInput[];
    },
  ) =>
    requestJson<UserRating>(`/api/v1/media/${encodeURIComponent(mediaId)}/rating`, {
      method: 'PUT',
      body: JSON.stringify(body),
    }),

  savePreferences: (
    mediaId: string,
    body: {
      preferred_audio_lang: string | null;
      preferred_audio_title: string | null;
      preferred_sub_lang: string | null;
      preferred_sub_format: string | null;
      subtitles_enabled: boolean;
    },
  ) =>
    requestJson<TrackPreferences>(`/api/v1/media/${encodeURIComponent(mediaId)}/preferences`, {
      method: 'PUT',
      body: JSON.stringify(body),
    }),

  saveProgress: (
    contentHash: string,
    body: {
      position_ms: number;
      duration_ms: number;
      locator?: string | null;
      progress_percent?: number | null;
      completed?: boolean | null;
      manual_override?: boolean;
      last_audio_stream_idx?: number | null;
      last_sub_stream_idx?: number | null;
      watched_delta_secs?: number;
    },
  ) =>
    requestJson<WatchProgressRecord>(`/api/v1/progress/${encodeURIComponent(contentHash)}`, {
      method: 'PUT',
      body: JSON.stringify({
        ...body,
        device_id: getLocalDeviceId(),
        client_updated_at_ms: Date.now(),
      }),
    }),

  removeFromContinueWatching: (mediaId: string) =>
    requestJson<void>(`/api/v1/continue-watching/${encodeURIComponent(mediaId)}`, {
      method: 'DELETE',
    }),

  createPlaybackSession: (body: {
    media_file_id: string;
    audio_stream_index?: number | null;
    subtitle_stream_index?: number | null;
    external_subtitle_id?: string | null;
    start_position_ms?: number | null;
    client_preset?: string;
  }) =>
    requestJson<PlaybackSessionResponse>('/api/v1/playback/session', {
      method: 'POST',
      body: JSON.stringify({
        client_preset: body.client_preset ?? detectClientPreset(),
        ...body,
      }),
    }),

  stopHlsSession: (sessionId: string) =>
    fetch(`/api/v1/hls/${encodeURIComponent(sessionId)}`, { method: 'DELETE' }).catch(() => {}),

  listSources: () => requestJson<StorageSource[]>('/api/v1/sources'),
  createSource: (
    body: {
      name: string;
      root_path: string;
      source_kind: string;
      library_type: string;
      is_hdd: boolean;
      watch_enabled: boolean;
    },
    scanNow = true,
  ) =>
    requestJson<{ source: StorageSource }>(`/api/v1/sources?scan_now=${scanNow}`, {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  deleteSource: (id: string) =>
    requestJson<void>(`/api/v1/sources/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  scanAll: () => requestJson<unknown>('/api/v1/scan', { method: 'POST' }),
  scanSource: (id: string) =>
    requestJson<unknown>(`/api/v1/sources/${encodeURIComponent(id)}/scan`, { method: 'POST' }),
  reparseLibrary: () =>
    requestJson<{
      files_checked: number;
      files_regrouped: number;
      orphan_items_removed: number;
      duration_ms: number;
    }>('/api/v1/library/reparse', { method: 'POST' }),
  getMetadataStatus: () => requestJson<MetadataStatusResponse>('/api/v1/metadata/status'),
  startMetadataBatch: (body: {
    kinds: string[];
    limit?: number;
    force_online?: boolean;
    embed_in_audio_tags?: boolean;
  }) =>
    requestJson<ArtworkJobStatus>('/api/v1/metadata/fetch', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  stopMetadataJob: () =>
    requestJson<ArtworkJobStatus>('/api/v1/metadata/stop', { method: 'POST' }),
  fetchSingleMetadata: (
    mediaId: string,
    opts?: { custom_query?: string; force_online?: boolean; embed_in_audio_tags?: boolean },
  ) =>
    requestJson<SingleFetchResult>(
      `/api/v1/media/${encodeURIComponent(mediaId)}/metadata/fetch`,
      {
        method: 'POST',
        body: JSON.stringify(opts ?? {}),
      },
    ),
  embedItemCover: (mediaId: string, force = false) =>
    requestJson<AudioEmbedSummary>(
      `/api/v1/media/${encodeURIComponent(mediaId)}/metadata/embed-cover`,
      {
        method: 'POST',
        body: JSON.stringify({ force }),
      },
    ),
};

export function artworkUrl(
  mediaId: string,
  kind: 'poster' | 'backdrop' | 'logo' = 'poster',
  version?: number | null,
  width?: number | null,
): string {
  const sp = new URLSearchParams();
  if (version) sp.set('v', String(version));
  if (width) sp.set('w', String(width));
  const q = sp.toString();
  return `/api/v1/media/${encodeURIComponent(mediaId)}/artwork/${kind}${q ? `?${q}` : ''}`;
}

export function previewUrl(fileId: string, width?: number | null): string {
  const q = width ? `?w=${width}` : '';
  return `/api/v1/media-files/${encodeURIComponent(fileId)}/preview${q}`;
}

export function streamUrl(fileId: string): string {
  return `/api/v1/stream/${encodeURIComponent(fileId)}`;
}
