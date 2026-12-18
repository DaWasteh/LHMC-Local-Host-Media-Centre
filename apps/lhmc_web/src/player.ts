import type HlsType from 'hls.js';
import { api, artworkUrl, getActiveProfileId, previewUrl, streamUrl } from './api';
import { focusFirstInActiveView, setOverlayTvFocus } from './spatial';
import {
  ParentalBlockedError,
  type KidsParentalStatus,
  type MediaFileRecord,
  type MediaSegment,
  type ParsedMusicTrackMeta,
  type PlaybackSessionResponse,
  type VideoAnalysisRecord,
} from './types';
import { esc, formatDuration, hashHue } from './utils';

export type VideoAspectMode = 'auto_crop' | 'original' | 'fill' | 'stretch';

const ASPECT_STORAGE_KEY = 'lhmc_video_aspect_mode';
const AUTO_SKIP_STORAGE_KEY = 'lhmc_auto_skip_segments';
const VOLUME_STORAGE_KEY = 'lhmc_player_volume';

interface LhmcAndroidBridgeGlobal {
  LHMCAndroid?: {
    enterVideoFullscreen?: () => void;
    exitVideoFullscreen?: () => void;
  };
}

export function parseMusicFileMeta(file: MediaFileRecord): ParsedMusicTrackMeta {
  if (!file.extra_meta_json || file.extra_meta_json === '{}') return {};
  try {
    const parsed = JSON.parse(file.extra_meta_json) as Record<string, unknown>;
    return {
      album: typeof parsed.album === 'string' && parsed.album.trim() ? parsed.album.trim() : undefined,
      genre: typeof parsed.genre === 'string' && parsed.genre.trim() ? parsed.genre.trim() : undefined,
      title: typeof parsed.title === 'string' && parsed.title.trim() ? parsed.title.trim() : undefined,
      artist: typeof parsed.artist === 'string' && parsed.artist.trim() ? parsed.artist.trim() : undefined,
      year: typeof parsed.year === 'number' && parsed.year > 1800 ? parsed.year : undefined,
      has_cover: parsed.has_cover === true,
    };
  } catch {
    return {};
  }
}

export interface PlayVideoOptions {
  fileId: string;
  title: string;
  subtitle?: string;
  audioStreamIndex?: number | null;
  subtitleStreamIndex?: number | null;
  externalSubtitleId?: string | null;
  startPositionMs?: number | null;
  nextEpisode?: { fileId: string; title: string; subtitle?: string } | null;
  isKidsProfile?: boolean;
  onProgressSaved?: () => void;
  onParentalBlocked?: (status: KidsParentalStatus) => void;
  onWatchTimerUpdated?: () => void;
}

export interface AudioQueueItem {
  file: MediaFileRecord;
  mediaItemId: string;
  itemUpdatedAt: number;
  albumTitle: string;
  artist?: string | null;
  trackTitle: string;
  album?: string | null;
  genre?: string | null;
  year?: number | null;
  hasEmbeddedCover: boolean;
}

export interface AudioNowPlayingState {
  active: boolean;
  playing: boolean;
  fileId: string | null;
  mediaItemId: string | null;
  trackTitle: string;
  artist: string;
  album: string;
  genre: string;
}

export interface AudioQueueMetaOptions {
  mediaItemId?: string;
  itemUpdatedAt?: number;
  isKidsProfile?: boolean;
  onParentalBlocked?: (st: KidsParentalStatus) => void;
  onOpenArtist?: (mediaItemId: string) => void;
  openNowPlaying?: boolean;
}

const SVG_ICONS = {
  play: '<svg class="ui-ico" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><polygon points="6,4 20,12 6,20"></polygon></svg>',
  pause: '<svg class="ui-ico" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="6" y="4" width="4.5" height="16" rx="1"></rect><rect x="13.5" y="4" width="4.5" height="16" rx="1"></rect></svg>',
  prev: '<svg class="ui-ico" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="5" y="5" width="2.5" height="14" rx="1"></rect><polygon points="19,5 9,12 19,19"></polygon></svg>',
  next: '<svg class="ui-ico" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><polygon points="5,5 15,12 5,19"></polygon><rect x="16.5" y="5" width="2.5" height="14" rx="1"></rect></svg>',
  shuffle: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="16 3 21 3 21 8"></polyline><line x1="4" y1="20" x2="21" y2="3"></line><polyline points="21 16 21 21 16 21"></polyline><line x1="15" y1="15" x2="21" y2="21"></line><line x1="4" y1="4" x2="9" y2="9"></line></svg>',
  repeat: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="17 1 21 5 17 9"></polyline><path d="M3 11V9a4 4 0 0 1 4-4h14"></path><polyline points="7 23 3 19 7 15"></polyline><path d="M21 13v2a4 4 0 0 1-4 4H3"></path></svg>',
  repeatOne: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="17 1 21 5 17 9"></polyline><path d="M3 11V9a4 4 0 0 1 4-4h14"></path><polyline points="7 23 3 19 7 15"></polyline><path d="M21 13v2a4 4 0 0 1-4 4H3"></path><text x="12" y="15" text-anchor="middle" fill="currentColor" stroke="none" font-size="9" font-weight="800">1</text></svg>',
  expand: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="15 3 21 3 21 9"></polyline><polyline points="9 21 3 21 3 15"></polyline><line x1="21" y1="3" x2="14" y2="10"></line><line x1="3" y1="21" x2="10" y2="14"></line></svg>',
  chevronDown: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="6 9 12 15 18 9"></polyline></svg>',
  close: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><line x1="6" y1="6" x2="18" y2="18"></line><line x1="18" y1="6" x2="6" y2="18"></line></svg>',
  volHigh: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" fill="currentColor"></polygon><path d="M15.5 8.5a5 5 0 0 1 0 7"></path><path d="M19 5a9.5 9.5 0 0 1 0 14"></path></svg>',
  volLow: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" fill="currentColor"></polygon><path d="M15.5 8.5a5 5 0 0 1 0 7"></path></svg>',
  volMute: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" fill="currentColor"></polygon><line x1="22" y1="9" x2="16" y2="15"></line><line x1="16" y1="9" x2="22" y2="15"></line></svg>',
  fullscreen: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="4 9 4 4 9 4"></polyline><polyline points="20 9 20 4 15 4"></polyline><polyline points="4 15 4 20 9 20"></polyline><polyline points="20 15 20 20 15 20"></polyline></svg>',
  crop: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="5" width="18" height="14" rx="2"></rect><line x1="3" y1="8.5" x2="21" y2="8.5" stroke-dasharray="2 2"></line><line x1="3" y1="15.5" x2="21" y2="15.5" stroke-dasharray="2 2"></line></svg>',
  sliders: '<svg class="ui-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path><line x1="8" y1="9" x2="16" y2="9"></line><line x1="8" y1="13" x2="13" y2="13"></line></svg>',
  skip: '<svg class="ui-ico" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><polygon points="4,5 13,12 4,19"></polygon><polygon points="12,5 21,12 12,19"></polygon></svg>',
};

function fmtClock(secs: number): string {
  if (!Number.isFinite(secs) || secs < 0) return '0:00';
  const total = Math.floor(secs);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

function loadSavedAspectMode(): VideoAspectMode {
  try {
    const v = localStorage.getItem(ASPECT_STORAGE_KEY);
    if (v === 'auto_crop' || v === 'original' || v === 'fill' || v === 'stretch') return v;
  } catch {
    // ignore
  }
  return 'auto_crop';
}

function loadSavedAutoSkip(): boolean {
  try {
    return localStorage.getItem(AUTO_SKIP_STORAGE_KEY) === '1';
  } catch {
    return false;
  }
}

function loadSavedVolume(): number {
  // Always start at 100% (1.0) so TV / smartphone hardware volume controls true loudness
  // without ever getting stuck muted or quiet across sessions.
  try {
    localStorage.removeItem(VOLUME_STORAGE_KEY);
  } catch {
    // ignore
  }
  return 1;
}

function segmentLabelDe(seg: MediaSegment, hasNextEp: boolean): string {
  switch (seg.segment_type) {
    case 'recap':
      return 'Rückblick überspringen';
    case 'intro':
      return 'Intro überspringen';
    case 'outro':
      return hasNextEp ? 'Nächste Folge' : 'Outro überspringen';
    case 'credits':
      return hasNextEp ? 'Nächste Folge' : 'Credits überspringen';
    default:
      return `${seg.label || 'Abschnitt'} überspringen`;
  }
}

export class UniversalPlayerController {
  // Video DOM
  private overlayEl: HTMLElement;
  private stageEl: HTMLElement;
  private videoEl: HTMLVideoElement;
  private titleEl: HTMLElement;
  private modeBadgeEl: HTMLElement;
  private cropBadgeEl: HTMLElement;
  private nextBtnEl: HTMLButtonElement;
  private loaderEl: HTMLElement;
  private loaderTextEl: HTMLElement;
  private tapPlayBtnEl: HTMLButtonElement;
  private errorBoxEl: HTMLElement;
  private errorMsgEl: HTMLElement;
  private skipBtnEl: HTMLButtonElement;
  private skipLabelEl: HTMLElement;
  private hudToastEl: HTMLElement;

  // In-video OSD controls
  private osdPlayBtn: HTMLButtonElement;
  private osdSeekBar: HTMLInputElement;
  private osdSeekFill: HTMLElement;
  private osdSeekSegments: HTMLElement;
  private osdTimeCur: HTMLElement;
  private osdTimeDur: HTMLElement;
  private osdMuteBtn: HTMLButtonElement;
  private osdVolSlider: HTMLInputElement;
  private osdAspectBtn: HTMLButtonElement;
  private osdSettingsBtn: HTMLButtonElement;
  private osdSettingsPopover: HTMLElement;
  private osdFsBtn: HTMLButtonElement;
  private audioSelectEl: HTMLSelectElement;
  private subSelectEl: HTMLSelectElement;
  private videoSpeedSelectEl: HTMLSelectElement;
  private autoSkipCheckboxEl: HTMLInputElement;

  // Audio mini dock + Spotify/Deezer full Now-Playing overlay
  private audioDockEl: HTMLElement;
  private audioEl: HTMLAudioElement;
  private dockCoverImg: HTMLImageElement;
  private dockCoverFallback: HTMLElement;
  private dockTitleEl: HTMLElement;
  private dockSubEl: HTMLElement;
  private dockPlayBtn: HTMLButtonElement;
  private dockShuffleBtn: HTMLButtonElement;
  private dockRepeatBtn: HTMLButtonElement;
  private dockSeekEl: HTMLInputElement;
  private dockTimeCur: HTMLElement;
  private dockTimeDur: HTMLElement;
  private dockVolEl: HTMLInputElement;
  private dockSpeedEl: HTMLSelectElement;

  private nowPlayingEl: HTMLElement;
  private npBgEl: HTMLElement;
  private npCoverImg: HTMLImageElement;
  private npCoverFallback: HTMLElement;
  private npTitleEl: HTMLElement;
  private npArtistEl: HTMLElement;
  private npAlbumEl: HTMLElement;
  private npMetaBadgesEl: HTMLElement;
  private npSeekEl: HTMLInputElement;
  private npTimeCur: HTMLElement;
  private npTimeDur: HTMLElement;
  private npPlayBtn: HTMLButtonElement;
  private npShuffleBtn: HTMLButtonElement;
  private npRepeatBtn: HTMLButtonElement;
  private npSpeedEl: HTMLSelectElement;
  private npVolEl: HTMLInputElement;
  private npQueueEl: HTMLElement;
  private npGoArtistBtn: HTMLButtonElement;

  // Video runtime state
  private hls: HlsType | null = null;
  private currentSession: PlaybackSessionResponse | null = null;
  private currentOpts: PlayVideoOptions | null = null;
  private currentAnalysis: VideoAnalysisRecord | null = null;
  private aspectMode: VideoAspectMode = loadSavedAspectMode();
  private autoSkipEnabled: boolean = loadSavedAutoSkip();
  private autoSkippedIds = new Set<string>();
  private activeSkipSegment: MediaSegment | null = null;
  private progressTimer: number | null = null;
  private osdHideTimer: number | null = null;
  private hudToastTimer: number | null = null;
  private waitingLoaderTimer: number | null = null;
  private lastTickAtMs = 0;
  private lastVideoTimeUpdateSec = -1;
  private lastHlsStallKickMs = 0;
  private hlsRecoverAttempts = 0;
  private androidFsActive = false;
  private isSeekingVideo = false;
  private isAdjustingVol = false;
  private osdVisible = true;
  private settingsOpen = false;
  private resizeListenerBound: () => void;

  // Audio runtime state
  private audioQueue: AudioQueueItem[] = [];
  private audioIndex = -1;
  private audioShuffle = false;
  private audioRepeat: 'off' | 'all' | 'one' = 'off';
  private audioProgressTimer: number | null = null;
  private isSeekingAudio = false;
  private onOpenArtistCb: ((mediaItemId: string) => void) | null = null;
  private audioListeners: Array<(state: AudioNowPlayingState) => void> = [];

  constructor(root: HTMLElement) {
    root.insertAdjacentHTML(
      'beforeend',
      `
      <div id="video-overlay" class="video-overlay hidden osd-visible">
        <div id="vp-stage" class="video-stage">
          <video id="vp-video" playsinline webkit-playsinline preload="auto" crossorigin="anonymous"></video>

          <div class="vp-osd-top">
            <div class="vp-top-meta">
              <div id="vp-title" class="vp-top-title"></div>
              <div class="vp-top-subrow">
                <span id="vp-mode" class="vp-top-mode"></span>
                <span id="vp-crop-badge" class="vp-crop-badge hidden"></span>
              </div>
            </div>
            <div class="vp-top-actions">
              <button id="vp-next" class="vp-osd-pill hidden" data-focusable>Nächste ${SVG_ICONS.next}</button>
              <button id="vp-close" class="vp-osd-pill" data-focusable>${SVG_ICONS.close}<span>Schließen</span></button>
            </div>
          </div>

          <div id="vp-loader" class="vp-center-overlay hidden">
            <div class="vp-spinner"></div>
            <div id="vp-loader-text" class="vp-loader-text">Starte Stream...</div>
          </div>

          <button id="vp-tap-play" class="vp-tap-play hidden" data-focusable>▶ Wiedergabe starten</button>

          <div id="vp-error" class="vp-center-overlay hidden">
            <div class="vp-error-card">
              <div style="font-weight:800;font-size:1rem;margin-bottom:6px">Wiedergabe konnte nicht gestartet werden</div>
              <div id="vp-error-msg" style="font-size:0.85rem;color:#cbd2e0;margin-bottom:14px"></div>
              <div style="display:flex;gap:10px;justify-content:center;flex-wrap:wrap">
                <button id="vp-retry" class="btn-primary" style="height:38px;padding:0 18px" data-focusable>↻ Erneut versuchen</button>
                <button id="vp-error-close" class="btn-secondary" style="height:38px;padding:0 16px" data-focusable>Schließen</button>
              </div>
            </div>
          </div>

          <div id="vp-hud-toast" class="vp-hud-toast hidden"></div>

          <button id="vp-skip-btn" class="vp-skip-btn hidden" data-focusable>
            <span class="vp-skip-icon">${SVG_ICONS.skip}</span>
            <span id="vp-skip-label">Intro überspringen</span>
          </button>

          <div id="vp-settings-popover" class="vp-settings-popover hidden">
            <div class="vp-settings-head">
              <span>Wiedergabe-Einstellungen</span>
              <button id="vp-settings-close" class="vp-icon-btn sm" type="button" data-focusable aria-label="Schließen">${SVG_ICONS.close}</button>
            </div>
            <div class="vp-settings-row">
              <label for="vp-audio-select">Sprachspur</label>
              <select id="vp-audio-select" class="vp-select" data-focusable></select>
            </div>
            <div class="vp-settings-row">
              <label for="vp-sub-select">Untertitel</label>
              <select id="vp-sub-select" class="vp-select" data-focusable></select>
            </div>
            <div class="vp-settings-row">
              <label for="vp-speed-select">Geschwindigkeit</label>
              <select id="vp-speed-select" class="vp-select" data-focusable>
                <option value="0.75">0.75×</option>
                <option value="1" selected>1.0× (Normal)</option>
                <option value="1.25">1.25×</option>
                <option value="1.5">1.5×</option>
                <option value="2">2.0×</option>
              </select>
            </div>
            <div class="vp-settings-block">
              <div class="vp-settings-label">Schwarze Balken &amp; Bildformat</div>
              <div class="vp-aspect-chips">
                <button type="button" class="vp-chip" data-vp-aspect="auto_crop" data-focusable>Auto (Balken weg)</button>
                <button type="button" class="vp-chip" data-vp-aspect="original" data-focusable>Original</button>
                <button type="button" class="vp-chip" data-vp-aspect="fill" data-focusable>Bild füllen</button>
                <button type="button" class="vp-chip" data-vp-aspect="stretch" data-focusable>Strecken</button>
              </div>
            </div>
            <label class="vp-check-row">
              <input id="vp-autoskip-chk" type="checkbox" data-focusable />
              <span>Intro &amp; Rückblick automatisch überspringen</span>
            </label>
            <div class="vp-settings-block">
              <div class="vp-settings-label">Skip-Marke ab aktueller Zeit speichern</div>
              <div class="vp-aspect-chips">
                <button type="button" class="vp-chip" data-mark-seg="intro" data-focusable>Intro (+90s)</button>
                <button type="button" class="vp-chip" data-mark-seg="recap" data-focusable>Rückblick (+60s)</button>
                <button type="button" class="vp-chip" data-mark-seg="outro" data-focusable>Outro ab hier</button>
                <button type="button" class="vp-chip" data-mark-seg="credits" data-focusable>Credits ab hier</button>
              </div>
            </div>
          </div>

          <div class="vp-osd-bottom">
            <div class="vp-seek-wrap">
              <span id="vp-time-cur" class="vp-time">0:00</span>
              <div class="vp-seek-track-box">
                <div class="vp-seek-bg"></div>
                <div id="vp-seek-fill" class="vp-seek-fill"></div>
                <div id="vp-seek-segments" class="vp-seek-segments"></div>
                <input id="vp-seek" class="vp-seek-input" type="range" min="0" max="1000" value="0" step="1" data-focusable aria-label="Wiedergabeposition" />
              </div>
              <span id="vp-time-dur" class="vp-time">0:00</span>
            </div>
            <div class="vp-btn-row">
              <div class="vp-btn-group">
                <button id="vp-play-btn" class="vp-icon-btn primary" type="button" data-focusable title="Play / Pause (Leertaste)">${SVG_ICONS.pause}</button>
                <button id="vp-rew-btn" class="vp-icon-btn" type="button" data-focusable title="-10 Sekunden (←)">-10s</button>
                <button id="vp-fwd-btn" class="vp-icon-btn" type="button" data-focusable title="+10 Sekunden (→)">+10s</button>
                <button id="vp-mute-btn" class="vp-icon-btn" type="button" data-focusable title="Stumm (M)">${SVG_ICONS.volHigh}</button>
                <input id="vp-vol" class="vp-vol-slider" type="range" min="0" max="1" step="0.05" value="1" data-focusable aria-label="Lautstärke" />
              </div>
              <div class="vp-btn-group">
                <button id="vp-aspect-btn" class="vp-osd-pill" type="button" data-focusable title="Schwarze Balken ausblenden / Bildformat wechseln">${SVG_ICONS.crop}<span>Auto-Balken</span></button>
                <button id="vp-settings-btn" class="vp-osd-pill" type="button" data-focusable title="Sprachspur, Untertitel & Einstellungen">${SVG_ICONS.sliders}<span>Ton &amp; UT</span></button>
                <button id="vp-fs-btn" class="vp-icon-btn" type="button" data-focusable title="Vollbild umschalten (F)">${SVG_ICONS.fullscreen}</button>
              </div>
            </div>
          </div>
        </div>
      </div>

      <audio id="ad-audio" preload="auto"></audio>

      <div id="audio-dock" class="audio-dock hidden">
        <button id="ad-open-np" class="ad-track-btn" type="button" data-focusable title="Große Musik-Ansicht mit Cover öffnen">
          <div class="ad-cover-wrap">
            <div id="ad-cover-fb" class="ad-cover-fallback">♫</div>
            <img id="ad-cover-img" class="ad-cover-img hidden" alt="Album Cover" />
          </div>
          <div class="audio-dock-meta">
            <div id="ad-title" class="ad-title"></div>
            <div id="ad-sub" class="ad-sub"></div>
          </div>
        </button>

        <div class="ad-center">
          <div class="ad-transport">
            <button id="ad-shuffle" class="ad-ctrl-btn" type="button" data-focusable title="Zufallswiedergabe">${SVG_ICONS.shuffle}</button>
            <button id="ad-prev" class="ad-ctrl-btn" type="button" data-focusable title="Vorheriger Titel">${SVG_ICONS.prev}</button>
            <button id="ad-play" class="ad-ctrl-btn ad-play-main" type="button" data-focusable title="Play / Pause">${SVG_ICONS.pause}</button>
            <button id="ad-next" class="ad-ctrl-btn" type="button" data-focusable title="Nächster Titel">${SVG_ICONS.next}</button>
            <button id="ad-repeat" class="ad-ctrl-btn" type="button" data-focusable title="Wiederholen">${SVG_ICONS.repeat}</button>
          </div>
          <div class="ad-seek-row">
            <span id="ad-cur" class="ad-time">0:00</span>
            <input id="ad-seek" class="ad-seek" type="range" min="0" max="1000" value="0" step="1" aria-label="Fortschritt" />
            <span id="ad-dur" class="ad-time">0:00</span>
          </div>
        </div>

        <div class="ad-right">
          <input id="ad-vol" class="ad-vol" type="range" min="0" max="1" step="0.05" value="1" aria-label="Lautstärke" title="Lautstärke" />
          <select id="ad-speed" class="filter-select ad-speed-sel" title="Wiedergabegeschwindigkeit">
            <option value="0.75">0.75×</option>
            <option value="1" selected>1.0×</option>
            <option value="1.25">1.25×</option>
            <option value="1.5">1.5×</option>
            <option value="1.75">1.75×</option>
            <option value="2">2.0×</option>
          </select>
          <button id="ad-expand" class="ad-ctrl-btn" type="button" data-focusable title="Vollbild / Cover-Ansicht">${SVG_ICONS.expand}</button>
          <button id="ad-close" class="ad-ctrl-btn" type="button" data-focusable title="Musik stoppen & schließen">${SVG_ICONS.close}</button>
        </div>
      </div>

      <div id="music-now-playing" class="music-np-overlay hidden" role="dialog" aria-modal="true" aria-label="Aktuelle Musikwiedergabe">
        <div id="np-bg" class="np-backdrop"></div>
        <div class="np-scrim"></div>
        <div class="np-shell">
          <div class="np-topbar">
            <div class="np-kicker">♫ LÄUFT GERADE · LHMC MUSIK</div>
            <div class="np-top-actions">
              <button id="np-go-artist" class="pill-btn hidden" type="button" data-focusable>Zum Interpreten</button>
              <button id="np-minimize" class="pill-btn" type="button" data-focusable>${SVG_ICONS.chevronDown}<span>Minimieren</span></button>
            </div>
          </div>

          <div class="np-body">
            <div class="np-left">
              <div class="np-cover-box">
                <div id="np-cover-fb" class="np-cover-fallback">♫</div>
                <img id="np-cover-img" class="np-cover-img hidden" alt="Album Cover" />
              </div>
              <div class="np-meta">
                <h2 id="np-title" class="np-title"></h2>
                <div id="np-artist" class="np-artist"></div>
                <div id="np-album" class="np-album"></div>
                <div id="np-badges" class="np-badges"></div>
              </div>
              <div class="np-seek-wrap">
                <input id="np-seek" class="np-seek" type="range" min="0" max="1000" value="0" step="1" aria-label="Song-Position" />
                <div class="np-times">
                  <span id="np-cur">0:00</span>
                  <span id="np-dur">0:00</span>
                </div>
              </div>
              <div class="np-controls">
                <button id="np-shuffle" class="np-btn" type="button" data-focusable title="Zufallswiedergabe">${SVG_ICONS.shuffle}</button>
                <button id="np-prev" class="np-btn" type="button" data-focusable title="Vorheriger Titel">${SVG_ICONS.prev}</button>
                <button id="np-play" class="np-btn np-btn-play" type="button" data-focusable title="Play / Pause">${SVG_ICONS.pause}</button>
                <button id="np-next" class="np-btn" type="button" data-focusable title="Nächster Titel">${SVG_ICONS.next}</button>
                <button id="np-repeat" class="np-btn" type="button" data-focusable title="Wiederholen">${SVG_ICONS.repeat}</button>
              </div>
              <div class="np-extra-row">
                <label class="np-extra-item">${SVG_ICONS.volHigh} <input id="np-vol" type="range" min="0" max="1" step="0.05" value="1" /></label>
                <label class="np-extra-item">Tempo
                  <select id="np-speed" class="filter-select" style="height:32px">
                    <option value="0.75">0.75×</option>
                    <option value="1" selected>1.0×</option>
                    <option value="1.25">1.25×</option>
                    <option value="1.5">1.5×</option>
                    <option value="2">2.0×</option>
                  </select>
                </label>
              </div>
            </div>

            <div class="np-right">
              <div class="np-queue-head">
                <h3>Warteschlange</h3>
                <span id="np-queue-count" class="shelf-count">0</span>
              </div>
              <div id="np-queue-list" class="np-queue-list"></div>
            </div>
          </div>
        </div>
      </div>
      `,
    );

    // Bind Video DOM refs
    this.overlayEl = root.querySelector('#video-overlay')!;
    this.stageEl = root.querySelector('#vp-stage')!;
    this.videoEl = root.querySelector('#vp-video')!;
    this.titleEl = root.querySelector('#vp-title')!;
    this.modeBadgeEl = root.querySelector('#vp-mode')!;
    this.cropBadgeEl = root.querySelector('#vp-crop-badge')!;
    this.nextBtnEl = root.querySelector('#vp-next')!;
    this.loaderEl = root.querySelector('#vp-loader')!;
    this.loaderTextEl = root.querySelector('#vp-loader-text')!;
    this.tapPlayBtnEl = root.querySelector('#vp-tap-play')!;
    this.errorBoxEl = root.querySelector('#vp-error')!;
    this.errorMsgEl = root.querySelector('#vp-error-msg')!;
    this.skipBtnEl = root.querySelector('#vp-skip-btn')!;
    this.skipLabelEl = root.querySelector('#vp-skip-label')!;
    this.hudToastEl = root.querySelector('#vp-hud-toast')!;

    this.osdPlayBtn = root.querySelector('#vp-play-btn')!;
    this.osdSeekBar = root.querySelector('#vp-seek')!;
    this.osdSeekFill = root.querySelector('#vp-seek-fill')!;
    this.osdSeekSegments = root.querySelector('#vp-seek-segments')!;
    this.osdTimeCur = root.querySelector('#vp-time-cur')!;
    this.osdTimeDur = root.querySelector('#vp-time-dur')!;
    this.osdMuteBtn = root.querySelector('#vp-mute-btn')!;
    this.osdVolSlider = root.querySelector('#vp-vol')!;
    this.osdAspectBtn = root.querySelector('#vp-aspect-btn')!;
    this.osdSettingsBtn = root.querySelector('#vp-settings-btn')!;
    this.osdSettingsPopover = root.querySelector('#vp-settings-popover')!;
    this.osdFsBtn = root.querySelector('#vp-fs-btn')!;
    this.audioSelectEl = root.querySelector('#vp-audio-select')!;
    this.subSelectEl = root.querySelector('#vp-sub-select')!;
    this.videoSpeedSelectEl = root.querySelector('#vp-speed-select')!;
    this.autoSkipCheckboxEl = root.querySelector('#vp-autoskip-chk')!;

    // Bind Audio DOM refs
    this.audioDockEl = root.querySelector('#audio-dock')!;
    this.audioEl = root.querySelector('#ad-audio')!;
    this.dockCoverImg = root.querySelector('#ad-cover-img')!;
    this.dockCoverFallback = root.querySelector('#ad-cover-fb')!;
    this.dockTitleEl = root.querySelector('#ad-title')!;
    this.dockSubEl = root.querySelector('#ad-sub')!;
    this.dockPlayBtn = root.querySelector('#ad-play')!;
    this.dockShuffleBtn = root.querySelector('#ad-shuffle')!;
    this.dockRepeatBtn = root.querySelector('#ad-repeat')!;
    this.dockSeekEl = root.querySelector('#ad-seek')!;
    this.dockTimeCur = root.querySelector('#ad-cur')!;
    this.dockTimeDur = root.querySelector('#ad-dur')!;
    this.dockVolEl = root.querySelector('#ad-vol')!;
    this.dockSpeedEl = root.querySelector('#ad-speed')!;

    this.nowPlayingEl = root.querySelector('#music-now-playing')!;
    this.npBgEl = root.querySelector('#np-bg')!;
    this.npCoverImg = root.querySelector('#np-cover-img')!;
    this.npCoverFallback = root.querySelector('#np-cover-fb')!;
    this.npTitleEl = root.querySelector('#np-title')!;
    this.npArtistEl = root.querySelector('#np-artist')!;
    this.npAlbumEl = root.querySelector('#np-album')!;
    this.npMetaBadgesEl = root.querySelector('#np-badges')!;
    this.npSeekEl = root.querySelector('#np-seek')!;
    this.npTimeCur = root.querySelector('#np-cur')!;
    this.npTimeDur = root.querySelector('#np-dur')!;
    this.npPlayBtn = root.querySelector('#np-play')!;
    this.npShuffleBtn = root.querySelector('#np-shuffle')!;
    this.npRepeatBtn = root.querySelector('#np-repeat')!;
    this.npSpeedEl = root.querySelector('#np-speed')!;
    this.npVolEl = root.querySelector('#np-vol')!;
    this.npQueueEl = root.querySelector('#np-queue-list')!;
    this.npGoArtistBtn = root.querySelector('#np-go-artist')!;

    const savedVol = loadSavedVolume();
    this.videoEl.volume = savedVol;
    this.videoEl.muted = false;
    this.audioEl.volume = savedVol;
    this.osdVolSlider.value = String(savedVol);
    this.dockVolEl.value = String(savedVol);
    this.npVolEl.value = String(savedVol);
    this.autoSkipCheckboxEl.checked = this.autoSkipEnabled;
    this.syncVideoVolumeUi();
    this.syncAspectUi();

    this.resizeListenerBound = () => {
      if (this.isVideoOpen()) this.applyVideoAspectTransform();
    };
    window.addEventListener('resize', this.resizeListenerBound);

    this.wireVideoEvents(root);
    this.wireAudioEvents(root);
  }

  // ==========================================================================
  // VIDEO PLAYER EVENTS & OSD CONTROLS
  // ==========================================================================

  private wireVideoEvents(root: HTMLElement): void {
    root.querySelector('#vp-close')!.addEventListener('click', () => void this.closeVideo());
    root.querySelector('#vp-error-close')!.addEventListener('click', () => void this.closeVideo());
    root.querySelector('#vp-retry')!.addEventListener('click', () => {
      if (this.currentOpts) void this.playVideo(this.currentOpts);
    });
    this.tapPlayBtnEl.addEventListener('click', () => {
      this.tapPlayBtnEl.classList.add('hidden');
      this.tryEnterFullscreen();
      void this.videoEl.play().catch((e) => this.showError(`Wiedergabe blockiert: ${(e as Error).message}`));
    });

    this.nextBtnEl.addEventListener('click', () => this.playNextEpisode());

    this.osdPlayBtn.addEventListener('click', () => {
      this.revealOsd();
      if (this.videoEl.paused) void this.videoEl.play().catch(() => {});
      else this.videoEl.pause();
    });

    root.querySelector('#vp-rew-btn')!.addEventListener('click', () => {
      this.revealOsd();
      this.seekRelative(-10);
    });
    root.querySelector('#vp-fwd-btn')!.addEventListener('click', () => {
      this.revealOsd();
      this.seekRelative(10);
    });

    this.osdMuteBtn.addEventListener('click', () => {
      this.revealOsd();
      this.videoEl.muted = !this.videoEl.muted;
      this.syncVideoVolumeUi();
    });
    this.osdVolSlider.addEventListener('input', () => {
      this.revealOsd();
      const v = Number(this.osdVolSlider.value);
      this.videoEl.volume = v;
      this.videoEl.muted = v === 0;
      try {
        localStorage.setItem(VOLUME_STORAGE_KEY, String(v));
      } catch {
        // ignore
      }
      this.syncVideoVolumeUi();
    });

    // Interactive Seek Bar
    this.osdSeekBar.addEventListener('input', () => {
      this.isSeekingVideo = true;
      this.revealOsd();
      const dur = this.getEffectiveVideoDurationSec();
      const pct = Number(this.osdSeekBar.value) / 1000;
      this.osdSeekFill.style.width = `${(pct * 100).toFixed(2)}%`;
      if (dur > 0) this.osdTimeCur.textContent = fmtClock(dur * pct);
    });
    this.osdSeekBar.addEventListener('change', () => {
      const dur = this.getEffectiveVideoDurationSec();
      const pct = Number(this.osdSeekBar.value) / 1000;
      this.isSeekingVideo = false;
      if (dur > 0 && Number.isFinite(this.videoEl.duration) && this.videoEl.duration > 0) {
        this.videoEl.currentTime = Math.min(this.videoEl.duration, Math.max(0, this.videoEl.duration * pct));
      }
      this.revealOsd();
    });

    // Aspect / Black-Bar Removal quick cycle button
    this.osdAspectBtn.addEventListener('click', () => {
      this.revealOsd();
      const order: VideoAspectMode[] = ['auto_crop', 'original', 'fill', 'stretch'];
      const next = order[(order.indexOf(this.aspectMode) + 1) % order.length];
      this.setAspectMode(next, true);
    });

    // Settings popover (Audio Track, Subtitles, Speed, Aspect, Auto-Skip, Manual Mark) INSIDE video window!
    this.osdSettingsBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      this.toggleSettingsPopover(!this.settingsOpen);
    });
    root.querySelector('#vp-settings-close')!.addEventListener('click', () => {
      this.toggleSettingsPopover(false);
    });

    root.querySelectorAll<HTMLButtonElement>('[data-vp-aspect]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const m = btn.dataset.vpAspect as VideoAspectMode;
        this.setAspectMode(m, true);
      });
    });

    this.autoSkipCheckboxEl.addEventListener('change', () => {
      this.autoSkipEnabled = this.autoSkipCheckboxEl.checked;
      try {
        localStorage.setItem(AUTO_SKIP_STORAGE_KEY, this.autoSkipEnabled ? '1' : '0');
      } catch {
        // ignore
      }
      this.showHudToast(
        this.autoSkipEnabled ? '⏭ Auto-Skip aktiv (Intro & Rückblick)' : 'Auto-Skip deaktiviert',
      );
    });

    root.querySelectorAll<HTMLButtonElement>('[data-mark-seg]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        if (!this.currentSession) return;
        const segType = btn.dataset.markSeg as 'intro' | 'recap' | 'outro' | 'credits';
        const curMs = Math.floor(this.getAbsolutePositionSec() * 1000);
        const durMs = Math.floor(this.getEffectiveVideoDurationSec() * 1000);
        const endMs =
          segType === 'intro'
            ? Math.min(durMs || curMs + 90_000, curMs + 90_000)
            : segType === 'recap'
              ? Math.min(durMs || curMs + 60_000, curMs + 60_000)
              : Math.max(curMs + 15_000, durMs || curMs + 120_000);
        try {
          const segs = await api.saveManualSegment(this.currentSession.media_file_id, {
            segment_type: segType,
            start_ms: curMs,
            end_ms: endMs,
            source: 'manual',
          });
          if (this.currentAnalysis) {
            this.currentAnalysis.segments = segs;
          } else {
            this.currentAnalysis = {
              media_file_id: this.currentSession.media_file_id,
              crop: null,
              segments: segs,
              crop_detected_at: null,
              segments_analyzed_at: Date.now(),
            };
          }
          this.renderSeekSegments();
          this.checkActiveSkipSegment();
          this.showHudToast(`🔖 ${segType.toUpperCase()}-Marke gespeichert (${fmtClock(curMs / 1000)})`);
        } catch {
          this.showHudToast('Marke konnte nicht gespeichert werden');
        }
      });
    });

    this.videoSpeedSelectEl.addEventListener('change', () => {
      const rate = Number(this.videoSpeedSelectEl.value) || 1;
      this.videoEl.playbackRate = rate;
      this.showHudToast(`⚡ Geschwindigkeit ${rate}×`);
    });

    this.audioSelectEl.addEventListener('change', () => {
      if (!this.currentOpts) return;
      const idx = Number(this.audioSelectEl.value);
      const posMs = Math.floor(this.getAbsolutePositionSec() * 1000);
      this.toggleSettingsPopover(false);
      void this.playVideo({
        ...this.currentOpts,
        audioStreamIndex: Number.isNaN(idx) ? null : idx,
        startPositionMs: posMs,
      });
    });

    this.subSelectEl.addEventListener('change', () => {
      this.applySelectedSubtitleTrack();
      const label = this.subSelectEl.options[this.subSelectEl.selectedIndex]?.textContent || '';
      this.showHudToast(`💬 Untertitel: ${label}`);
    });

    this.osdFsBtn.addEventListener('click', () => {
      this.revealOsd();
      this.toggleFullscreen();
    });

    this.skipBtnEl.addEventListener('click', (e) => {
      e.stopPropagation();
      this.executeActiveSkip();
    });

    // Clicking/tapping the video surface toggles OSD (and double-click toggles fullscreen)
    this.videoEl.addEventListener('click', () => {
      if (this.settingsOpen) {
        this.toggleSettingsPopover(false);
        return;
      }
      if (this.osdVisible && !this.videoEl.paused) {
        this.hideOsd();
      } else {
        this.revealOsd();
      }
    });
    this.videoEl.addEventListener('dblclick', () => {
      this.toggleFullscreen();
    });

    let lastMouseMove = 0;
    this.overlayEl.addEventListener('mousemove', () => {
      const now = Date.now();
      if (now - lastMouseMove > 220) {
        lastMouseMove = now;
        this.revealOsd();
      }
    });

    // Video media events
    this.videoEl.addEventListener('playing', () => {
      this.hideLoader();
      this.tapPlayBtnEl.classList.add('hidden');
      this.osdPlayBtn.innerHTML = SVG_ICONS.pause;
      this.lastTickAtMs = Date.now();
      this.applyVideoAspectTransform();
      this.scheduleOsdHide();
    });

    this.videoEl.addEventListener('pause', () => {
      this.hideLoader();
      this.osdPlayBtn.innerHTML = SVG_ICONS.play;
      this.revealOsd(true);
      void this.flushVideoProgress(false, true);
    });

    this.videoEl.addEventListener('canplay', () => {
      this.hideLoader();
      this.applyVideoAspectTransform();
    });

    this.videoEl.addEventListener('canplaythrough', () => {
      this.hideLoader();
    });

    this.videoEl.addEventListener('loadedmetadata', () => {
      this.applyVideoAspectTransform();
      this.renderSeekSegments();
      this.updateVideoSeekUi();
    });

    this.videoEl.addEventListener('timeupdate', () => {
      const ct = this.videoEl.currentTime || 0;
      if (
        !this.videoEl.paused &&
        (this.videoEl.readyState >= 3 || (this.lastVideoTimeUpdateSec >= 0 && ct > this.lastVideoTimeUpdateSec + 0.04))
      ) {
        this.hideLoader();
      }
      this.lastVideoTimeUpdateSec = ct;
      this.updateVideoSeekUi();
      this.checkActiveSkipSegment();
    });

    this.videoEl.addEventListener('waiting', () => {
      if (!this.currentSession || this.videoEl.paused) return;
      if (this.waitingLoaderTimer != null) clearTimeout(this.waitingLoaderTimer);
      this.waitingLoaderTimer = window.setTimeout(() => {
        this.waitingLoaderTimer = null;
        if (this.currentSession && !this.videoEl.paused && this.videoEl.readyState < 3) {
          this.showLoader('Puffere Stream...');
        }
      }, 320);
    });

    window.addEventListener('orientationchange', () => {
      if (!this.isVideoOpen()) return;
      window.setTimeout(() => this.applyVideoAspectTransform(), 160);
    });

    this.videoEl.addEventListener('error', () => {
      if (!this.currentSession) return;
      const mediaErr = this.videoEl.error;
      const codeMap: Record<number, string> = {
        1: 'Wiedergabe abgebrochen',
        2: 'Netzwerkfehler beim Streamen',
        3: 'Video-Dekodierfehler auf diesem Gerät',
        4: 'Format wird von diesem Browser nicht direkt unterstützt',
      };
      this.showError(codeMap[mediaErr?.code ?? 0] ?? 'Unbekannter Medienfehler');
    });

    this.videoEl.addEventListener('ended', () => {
      void this.flushVideoProgress(true, true);
      if (this.currentOpts?.nextEpisode) {
        this.playNextEpisode();
      } else {
        this.revealOsd(true);
      }
    });

    // Video keyboard & LG webOS / Smart-TV D-Pad Remote Navigation:
    // - Left/Right ONLY seek ±10s when watching clean video (OSD hidden) OR when the timeline (#vp-seek) is focused!
    // - Whenever OSD buttons/controls are focused, Arrow keys move the white focus box cleanly across controls!
    window.addEventListener('keydown', (e) => {
      if (!this.isVideoOpen()) return;
      const kc = e.keyCode;
      const active = document.activeElement as HTMLElement | null;

      // Dedicated TV remote media transport keys ALWAYS act directly
      if (kc === 417) {
        e.preventDefault();
        this.seekRelative(10);
        return;
      }
      if (kc === 412) {
        e.preventDefault();
        this.seekRelative(-10);
        return;
      }
      if (kc === 415) {
        e.preventDefault();
        void this.videoEl.play().catch(() => {});
        return;
      }
      if (kc === 19) {
        e.preventDefault();
        this.videoEl.pause();
        return;
      }

      // Back / Escape / Stop
      if (e.key === 'Escape' || kc === 461 || kc === 10009 || kc === 413) {
        e.preventDefault();
        e.stopPropagation();
        if (this.isAdjustingVol) {
          this.setVolumeAdjustMode(false);
        } else if (this.settingsOpen) {
          this.toggleSettingsPopover(false);
          setOverlayTvFocus(this.osdSettingsBtn);
        } else {
          void this.closeVideo();
        }
        return;
      }

      // Keyboard quick hotkeys
      if (e.key === 's' || e.key === 'S') {
        if (this.activeSkipSegment) {
          e.preventDefault();
          this.executeActiveSkip();
          return;
        }
      }
      if (e.key === 'z' || e.key === 'Z') {
        e.preventDefault();
        this.osdAspectBtn.click();
        return;
      }
      if (e.key === 'f' || e.key === 'F') {
        e.preventDefault();
        this.toggleFullscreen();
        return;
      }
      if (e.key === 'm' || e.key === 'M') {
        e.preventDefault();
        this.osdMuteBtn.click();
        return;
      }

      const dir: 'up' | 'down' | 'left' | 'right' | null =
        e.key === 'ArrowUp' || e.key === 'Up' || kc === 38
          ? 'up'
          : e.key === 'ArrowDown' || e.key === 'Down' || kc === 40
            ? 'down'
            : e.key === 'ArrowLeft' || e.key === 'Left' || kc === 37
              ? 'left'
              : e.key === 'ArrowRight' || e.key === 'Right' || kc === 39
                ? 'right'
                : null;
      const isOk = e.key === 'Enter' || kc === 13;

      // Spacebar / 'k' toggles Play/Pause outside selects
      if (e.key === ' ' || e.key === 'k') {
        if (active?.tagName !== 'SELECT') {
          e.preventDefault();
          this.revealOsd();
          if (this.videoEl.paused) void this.videoEl.play().catch(() => {});
          else this.videoEl.pause();
        }
        return;
      }

      // 1. Settings Popover Open -> trap D-Pad navigation cleanly inside #vp-settings-popover!
      if (this.settingsOpen) {
        this.revealOsd(true);
        if (isOk && active && this.osdSettingsPopover.contains(active)) {
          if (active.tagName === 'BUTTON') {
            e.preventDefault();
            active.click();
          } else if (active.tagName === 'INPUT' && (active as HTMLInputElement).type === 'checkbox') {
            e.preventDefault();
            (active as HTMLInputElement).checked = !(active as HTMLInputElement).checked;
            active.dispatchEvent(new Event('change', { bubbles: true }));
          }
          return;
        }
        if (dir) {
          e.preventDefault();
          this.moveVideoOsdFocus(this.osdSettingsPopover, dir);
        }
        return;
      }

      // 2. Clean Fullscreen Video (OSD hidden!) -> Left/Right seek directly, Up/Down reveal OSD & focus!
      if (!this.osdVisible) {
        if (dir === 'right') {
          e.preventDefault();
          this.seekRelative(10);
          return;
        }
        if (dir === 'left') {
          e.preventDefault();
          this.seekRelative(-10);
          return;
        }
        if (dir === 'down') {
          e.preventDefault();
          this.revealOsd();
          setOverlayTvFocus(this.osdPlayBtn);
          return;
        }
        if (dir === 'up') {
          e.preventDefault();
          this.revealOsd();
          setOverlayTvFocus(this.activeSkipSegment ? this.skipBtnEl : this.osdSeekBar);
          return;
        }
        if (isOk) {
          e.preventDefault();
          if (this.activeSkipSegment) {
            this.executeActiveSkip();
          } else {
            this.revealOsd();
            if (this.videoEl.paused) void this.videoEl.play().catch(() => {});
            else this.videoEl.pause();
            setOverlayTvFocus(this.osdPlayBtn);
          }
        }
        return;
      }

      // 3. OSD IS VISIBLE -> keep it open while navigating!
      this.revealOsd();

      // Volume slider adjust mode (activated via OK on #vp-vol)
      if (active === this.osdVolSlider && this.isAdjustingVol) {
        if (dir === 'left' || dir === 'right') {
          e.preventDefault();
          const delta = dir === 'right' ? 0.1 : -0.1;
          const nextVol = Math.round(Math.max(0, Math.min(1, this.videoEl.volume + delta)) * 100) / 100;
          this.videoEl.volume = nextVol;
          this.videoEl.muted = nextVol === 0;
          try {
            localStorage.setItem(VOLUME_STORAGE_KEY, String(nextVol));
          } catch {
            // ignore
          }
          this.syncVideoVolumeUi();
          this.showHudToast(`🔊 Lautstärke: ${Math.round(nextVol * 100)} %`);
          return;
        }
        if (isOk) {
          e.preventDefault();
          this.setVolumeAdjustMode(false);
          return;
        }
        if (dir === 'up' || dir === 'down') {
          e.preventDefault();
          this.setVolumeAdjustMode(false);
          this.moveVideoOsdFocus(this.overlayEl, dir);
          return;
        }
      }

      // Timeline (#vp-seek) is focused -> Left/Right seek ±10s, Up/Down move to buttons/skip/topbar!
      if (active === this.osdSeekBar) {
        if (dir === 'right') {
          e.preventDefault();
          this.seekRelative(10);
          return;
        }
        if (dir === 'left') {
          e.preventDefault();
          this.seekRelative(-10);
          return;
        }
        if (dir === 'down') {
          e.preventDefault();
          setOverlayTvFocus(this.osdPlayBtn);
          return;
        }
        if (dir === 'up') {
          e.preventDefault();
          const topTarget = this.activeSkipSegment
            ? this.skipBtnEl
            : (this.overlayEl.querySelector<HTMLElement>('#vp-close') ?? this.osdPlayBtn);
          setOverlayTvFocus(topTarget);
          return;
        }
        if (isOk) {
          e.preventDefault();
          if (this.videoEl.paused) void this.videoEl.play().catch(() => {});
          else this.videoEl.pause();
          return;
        }
      }

      // OK / Enter on any focused OSD control
      if (isOk) {
        if (active === this.osdVolSlider) {
          e.preventDefault();
          this.setVolumeAdjustMode(!this.isAdjustingVol);
          return;
        }
        if (active && this.overlayEl.contains(active) && active.tagName === 'BUTTON') {
          e.preventDefault();
          active.click();
          return;
        }
        e.preventDefault();
        if (this.videoEl.paused) void this.videoEl.play().catch(() => {});
        else this.videoEl.pause();
        return;
      }

      // Arrow keys while OSD is visible -> move white focus ring cleanly across OSD buttons & rows!
      if (dir) {
        e.preventDefault();
        this.moveVideoOsdFocus(this.overlayEl, dir);
      }
    });
  }

  private setVolumeAdjustMode(active: boolean): void {
    this.isAdjustingVol = active;
    this.osdVolSlider.classList.toggle('vol-adjusting', active);
    if (active) {
      this.showHudToast(
        `🔊 Lautstärke: ${Math.round(this.videoEl.volume * 100)} % (◀ ▶ ändern, OK fertig)`,
      );
    }
  }

  private moveVideoOsdFocus(root: HTMLElement, dir: 'up' | 'down' | 'left' | 'right'): void {
    const isVisible = (el: HTMLElement) => {
      if (el.hasAttribute('disabled') || el.classList.contains('hidden')) return false;
      // Exclude popover controls when popover is closed
      if (root === this.overlayEl && !this.settingsOpen && this.osdSettingsPopover.contains(el)) {
        return false;
      }
      const r = el.getBoundingClientRect();
      return r.width > 2 && r.height > 2;
    };

    const focusables = Array.from(root.querySelectorAll<HTMLElement>('[data-focusable]')).filter(isVisible);
    if (focusables.length === 0) return;

    const current =
      document.activeElement && focusables.includes(document.activeElement as HTMLElement)
        ? (document.activeElement as HTMLElement)
        : null;

    if (!current) {
      const start =
        root === this.osdSettingsPopover
          ? focusables[0]
          : dir === 'up' && this.activeSkipSegment
            ? this.skipBtnEl
            : this.osdPlayBtn;
      setOverlayTvFocus(isVisible(start) ? start : focusables[0]);
      return;
    }

    // Dedicated clean Left/Right ribbon inside bottom button row (.vp-btn-row) & topbar (.vp-top-actions)
    if (root === this.overlayEl && (dir === 'left' || dir === 'right')) {
      const rowContainer = current.closest('.vp-btn-row') ?? current.closest('.vp-top-actions');
      if (rowContainer) {
        const rowItems = Array.from(rowContainer.querySelectorAll<HTMLElement>('[data-focusable]')).filter(
          isVisible,
        );
        const idx = rowItems.indexOf(current);
        if (idx >= 0) {
          const nextIdx = dir === 'right' ? idx + 1 : idx - 1;
          if (nextIdx >= 0 && nextIdx < rowItems.length) {
            setOverlayTvFocus(rowItems[nextIdx]);
          }
          return;
        }
      }
    }

    // Explicit Up from bottom button row always lands cleanly on the timeline (#vp-seek)
    if (root === this.overlayEl && dir === 'up' && current.closest('.vp-btn-row')) {
      if (isVisible(this.osdSeekBar)) {
        setOverlayTvFocus(this.osdSeekBar);
        return;
      }
    }

    // 2D geometric spatial stepping for everything else (settings popover, topbar <-> skip <-> seek)
    const curRect = current.getBoundingClientRect();
    const cx = curRect.left + curRect.width / 2;
    const cy = curRect.top + curRect.height / 2;

    let best: HTMLElement | null = null;
    let bestScore = Number.POSITIVE_INFINITY;

    for (const el of focusables) {
      if (el === current) continue;
      const r = el.getBoundingClientRect();
      const dx = r.left + r.width / 2 - cx;
      const dy = r.top + r.height / 2 - cy;

      let primary = 0;
      let secondary = 0;
      if (dir === 'right') {
        if (dx <= 6) continue;
        primary = dx;
        secondary = Math.abs(dy);
      } else if (dir === 'left') {
        if (dx >= -6) continue;
        primary = -dx;
        secondary = Math.abs(dy);
      } else if (dir === 'down') {
        if (dy <= 6) continue;
        primary = dy;
        secondary = Math.abs(dx);
      } else {
        if (dy >= -6) continue;
        primary = -dy;
        secondary = Math.abs(dx);
      }

      const overlapBonus =
        dir === 'up' || dir === 'down'
          ? r.left < curRect.right && r.right > curRect.left
            ? 0.55
            : 1.0
          : r.top < curRect.bottom && r.bottom > curRect.top
            ? 0.55
            : 1.0;

      const score = (primary + secondary * 2.4) * overlapBonus;
      if (score < bestScore) {
        bestScore = score;
        best = el;
      }
    }

    if (best) {
      setOverlayTvFocus(best);
    }
  }

  private getEffectiveVideoDurationSec(): number {
    if (this.currentSession?.duration_ms && this.currentSession.duration_ms > 0) {
      return this.currentSession.duration_ms / 1000;
    }
    if (Number.isFinite(this.videoEl.duration) && this.videoEl.duration > 0) {
      return this.videoEl.duration;
    }
    return 0;
  }

  private getAbsolutePositionSec(): number {
    const baseOffsetSec = this.currentSession?.hls_session_id
      ? this.currentSession.resume_position_ms / 1000
      : 0;
    return Math.max(0, baseOffsetSec + (this.videoEl.currentTime || 0));
  }

  private seekRelative(deltaSecs: number): void {
    if (!Number.isFinite(this.videoEl.duration) || this.videoEl.duration <= 0) return;
    const next = Math.max(0, Math.min(this.videoEl.duration, this.videoEl.currentTime + deltaSecs));
    this.videoEl.currentTime = next;
    this.showHudToast(deltaSecs > 0 ? `⏩ +${deltaSecs}s` : `⏪ ${deltaSecs}s`);
  }

  private updateVideoSeekUi(): void {
    const dur = this.getEffectiveVideoDurationSec();
    const cur = this.getAbsolutePositionSec();
    this.osdTimeDur.textContent = fmtClock(dur);
    if (!this.isSeekingVideo) {
      this.osdTimeCur.textContent = fmtClock(cur);
      const pct = dur > 0 ? Math.max(0, Math.min(1, cur / dur)) : 0;
      this.osdSeekBar.value = String(Math.round(pct * 1000));
      this.osdSeekFill.style.width = `${(pct * 100).toFixed(2)}%`;
    }
  }

  private syncVideoVolumeUi(): void {
    const muted = this.videoEl.muted || this.videoEl.volume === 0;
    this.osdMuteBtn.innerHTML = muted
      ? SVG_ICONS.volMute
      : this.videoEl.volume < 0.5
        ? SVG_ICONS.volLow
        : SVG_ICONS.volHigh;
    this.osdVolSlider.value = String(muted ? 0 : this.videoEl.volume);
  }

  private revealOsd(keepOpen = false): void {
    this.osdVisible = true;
    this.overlayEl.classList.add('osd-visible');
    if (this.osdHideTimer != null) {
      clearTimeout(this.osdHideTimer);
      this.osdHideTimer = null;
    }
    if (!keepOpen && !this.videoEl.paused && !this.settingsOpen) {
      this.scheduleOsdHide();
    }
  }

  private scheduleOsdHide(): void {
    if (this.osdHideTimer != null) clearTimeout(this.osdHideTimer);
    if (this.settingsOpen || this.videoEl.paused || this.isAdjustingVol) return;
    const delayMs = document.body.classList.contains('tv-mode') ? 6000 : 3800;
    this.osdHideTimer = window.setTimeout(() => {
      if (!this.videoEl.paused && !this.settingsOpen && !this.isAdjustingVol) {
        this.hideOsd();
      }
    }, delayMs);
  }

  private hideOsd(): void {
    this.osdVisible = false;
    this.setVolumeAdjustMode(false);
    this.overlayEl.classList.remove('osd-visible');
    const active = document.activeElement as HTMLElement | null;
    if (active && this.overlayEl.contains(active)) {
      active.blur();
      setOverlayTvFocus(null);
    }
    if (this.osdHideTimer != null) {
      clearTimeout(this.osdHideTimer);
      this.osdHideTimer = null;
    }
  }

  private toggleSettingsPopover(open: boolean): void {
    this.settingsOpen = open;
    this.setVolumeAdjustMode(false);
    this.osdSettingsPopover.classList.toggle('hidden', !open);
    this.osdSettingsBtn.classList.toggle('active', open);
    if (open) {
      this.revealOsd(true);
      if (document.body.classList.contains('tv-mode') || document.body.classList.contains('dpad-active')) {
        setOverlayTvFocus(this.audioSelectEl);
      }
    } else {
      this.scheduleOsdHide();
    }
  }

  private showHudToast(msg: string): void {
    this.hudToastEl.textContent = msg;
    this.hudToastEl.classList.remove('hidden');
    if (this.hudToastTimer != null) clearTimeout(this.hudToastTimer);
    this.hudToastTimer = window.setTimeout(() => {
      this.hudToastEl.classList.add('hidden');
    }, 2400);
  }

  private setAspectMode(mode: VideoAspectMode, showFeedback = false): void {
    this.aspectMode = mode;
    try {
      localStorage.setItem(ASPECT_STORAGE_KEY, mode);
    } catch {
      // ignore
    }
    this.syncAspectUi();
    const appliedDesc = this.applyVideoAspectTransform();
    if (showFeedback) {
      const labels: Record<VideoAspectMode, string> = {
        auto_crop: appliedDesc || 'Auto: Keine schwarzen Balken erkannt (Original)',
        original: 'Original-Seitenverhältnis (1:1)',
        fill: appliedDesc || 'Bild füllen (Vollbild-Zoom)',
        stretch: 'Vollbild strecken',
      };
      this.showHudToast(labels[mode]);
    }
  }

  private syncAspectUi(): void {
    const shortLabels: Record<VideoAspectMode, string> = {
      auto_crop: 'Auto-Balken',
      original: 'Original',
      fill: 'Zoom',
      stretch: 'Strecken',
    };
    this.osdAspectBtn.innerHTML = `${SVG_ICONS.crop}<span>${shortLabels[this.aspectMode]}</span>`;
    this.osdAspectBtn.classList.toggle('active', this.aspectMode !== 'original');
    this.overlayEl.querySelectorAll<HTMLButtonElement>('[data-vp-aspect]').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.vpAspect === this.aspectMode);
    });
  }

  /**
   * Removes burned-in top/bottom (letterbox) or left/right (pillarbox) black bars cleanly
   * using REAL layout dimensions (`width`/`height`/`left`/`top` in `%`) on `<video>` inside
   * `overflow: hidden` `.video-stage`.
   *
   * Why layout geometry instead of CSS `transform: scale()`?
   * LG webOS 4.5 (Chrome 53) renders `<video>` via a hardware video hole-punch plane that
   * ignores CSS `transform` and `object-fit` on `<video>`, whereas resizing the `<video>`
   * element's actual layout box works reliably across LG webOS 4.5, webOS 23, Android, and PC!
   */
  private applyVideoAspectTransform(): string | null {
    const v = this.videoEl;
    v.style.objectFit = 'contain';
    v.style.width = '100%';
    v.style.height = '100%';
    v.style.left = '0%';
    v.style.top = '0%';
    v.style.transform = '';
    (v.style as unknown as { webkitTransform?: string }).webkitTransform = '';
    this.cropBadgeEl.classList.add('hidden');

    if (this.aspectMode === 'original') {
      return null;
    }

    const stageRect = this.stageEl.getBoundingClientRect();
    const sw = stageRect.width || window.innerWidth || 1920;
    const sh = stageRect.height || window.innerHeight || 1080;
    const stageRatio = sw / sh;

    const vw = v.videoWidth || this.currentAnalysis?.crop?.video_width || 16;
    const vh = v.videoHeight || this.currentAnalysis?.crop?.video_height || 9;
    const videoRatio = vw / vh;

    const applyBoxScale = (scale: number, offsetYPct = 0) => {
      const pct = (scale * 100).toFixed(2);
      const leftPct = (-((scale - 1) * 50)).toFixed(2);
      const topPct = (-((scale - 1) * 50) + offsetYPct * scale).toFixed(2);
      v.style.width = `${pct}%`;
      v.style.height = `${pct}%`;
      v.style.left = `${leftPct}%`;
      v.style.top = `${topPct}%`;
    };

    if (this.aspectMode === 'stretch') {
      v.style.objectFit = 'fill';
      // On legacy engines where hardware <video> ignores `object-fit: fill`, also apply box fill fallback
      if (document.documentElement.classList.contains('legacy-css')) {
        const stretchScale = Math.min(1.6, Math.max(stageRatio / videoRatio, videoRatio / stageRatio, 1.15));
        applyBoxScale(stretchScale, 0);
      }
      this.cropBadgeEl.textContent = 'Gestreckt / Vollbild';
      this.cropBadgeEl.classList.remove('hidden');
      return 'Vollbild strecken';
    }

    const crop = this.currentAnalysis?.crop;

    if (this.aspectMode === 'fill') {
      // Exact scale to cover viewport (4:3 -> 1.33× on 16:9 TV; 2.39:1 -> 1.35×; minimum 1.18× so Zoom is always visible)
      const coverScale = Math.max(stageRatio / videoRatio, videoRatio / stageRatio);
      const cropScale = crop?.has_letterbox ? crop.recommended_scale : 1.0;
      const totalScale = Math.min(2.1, Math.max(coverScale, cropScale, 1.18));
      const centerOffsetY =
        crop?.has_letterbox && crop.video_height > 0
          ? ((crop.video_height / 2 - (crop.crop_y + crop.crop_h / 2)) / crop.video_height) * 100
          : 0;
      applyBoxScale(totalScale, centerOffsetY);
      const txt = `Zoom ${totalScale.toFixed(2)}×`;
      this.cropBadgeEl.textContent = txt;
      this.cropBadgeEl.classList.remove('hidden');
      return `Bild füllen (${totalScale.toFixed(2)}×)`;
    }

    // `auto_crop`: Remove burned-in letterbox/pillarbox black bars detected by FFmpeg cropdetect,
    // AND gently reduce black bars on wide 2.39:1 cinema films playing on 16:9 landscape displays!
    if (crop && crop.has_letterbox && crop.recommended_scale > 1.04) {
      const centerOffsetY =
        crop.video_height > 0
          ? ((crop.video_height / 2 - (crop.crop_y + crop.crop_h / 2)) / crop.video_height) * 100
          : 0;
      const s = Math.min(1.85, crop.recommended_scale);
      applyBoxScale(s, Math.abs(centerOffsetY) > 0.5 ? centerOffsetY : 0);
      const activeAr = (crop.crop_w / Math.max(1, crop.crop_h)).toFixed(2);
      const txt = `Balken weg (${activeAr}:1 · ${s.toFixed(2)}×)`;
      this.cropBadgeEl.textContent = txt;
      this.cropBadgeEl.classList.remove('hidden');
      return `Auto: Schwarze Balken entfernt (${s.toFixed(2)}×)`;
    }

    // Fallback when file has NO burned-in bars, e.g. natively cropped 2.39:1 cinema file on 16:9 TV/landscape:
    // Gently zoom up to 1.32x so black letterbox bars shrink significantly without cropping faces!
    // Never trigger on portrait viewports or 4:3/16:9 content.
    if (stageRatio >= 1.2 && videoRatio >= 2.05 && videoRatio > stageRatio * 1.12) {
      const s = Math.min(1.32, videoRatio / stageRatio);
      applyBoxScale(s, 0);
      const txt = `Balken reduziert (${s.toFixed(2)}×)`;
      this.cropBadgeEl.textContent = txt;
      this.cropBadgeEl.classList.remove('hidden');
      return `Auto: Kinobalken reduziert (${s.toFixed(2)}×)`;
    }

    return null;
  }

  private renderSeekSegments(): void {
    const segs = this.currentAnalysis?.segments ?? [];
    const durMs = this.getEffectiveVideoDurationSec() * 1000;
    if (!durMs || segs.length === 0) {
      this.osdSeekSegments.innerHTML = '';
      return;
    }
    this.osdSeekSegments.innerHTML = segs
      .map((s) => {
        const left = Math.max(0, Math.min(100, (s.start_ms / durMs) * 100));
        const width = Math.max(0.8, Math.min(100 - left, ((s.end_ms - s.start_ms) / durMs) * 100));
        return `<span class="vp-seg-mark vp-seg-${esc(s.segment_type)}" style="left:${left.toFixed(2)}%;width:${width.toFixed(2)}%" title="${esc(s.label || s.segment_type)}"></span>`;
      })
      .join('');
  }

  private checkActiveSkipSegment(): void {
    const segs = this.currentAnalysis?.segments ?? [];
    if (segs.length === 0 || !this.currentSession) {
      this.setActiveSkipSegment(null);
      return;
    }
    const posMs = this.getAbsolutePositionSec() * 1000;
    const hit = segs.find((s) => posMs >= s.start_ms && posMs < s.end_ms - 1200) ?? null;

    if (
      hit &&
      this.autoSkipEnabled &&
      (hit.segment_type === 'intro' || hit.segment_type === 'recap') &&
      !this.autoSkippedIds.has(hit.id)
    ) {
      this.autoSkippedIds.add(hit.id);
      this.setActiveSkipSegment(hit);
      this.executeActiveSkip(true);
      return;
    }

    this.setActiveSkipSegment(hit);
  }

  private setActiveSkipSegment(seg: MediaSegment | null): void {
    if (this.activeSkipSegment?.id === seg?.id) return;
    this.activeSkipSegment = seg;
    if (!seg) {
      this.skipBtnEl.classList.add('hidden');
      return;
    }
    const hasNext = Boolean(this.currentOpts?.nextEpisode);
    this.skipLabelEl.textContent = segmentLabelDe(seg, hasNext);
    this.skipBtnEl.classList.remove('hidden');
  }

  private executeActiveSkip(isAuto = false): void {
    const seg = this.activeSkipSegment;
    if (!seg || !this.currentSession) return;

    const hasNext = Boolean(this.currentOpts?.nextEpisode);
    const durMs = this.getEffectiveVideoDurationSec() * 1000;
    const isNearEnd = durMs > 0 && seg.end_ms >= durMs - 15_000;

    if ((seg.segment_type === 'credits' || seg.segment_type === 'outro') && hasNext && isNearEnd) {
      this.showHudToast('⏭ Starte nächste Folge...');
      this.playNextEpisode();
      return;
    }

    const baseOffsetMs = this.currentSession.hls_session_id
      ? this.currentSession.resume_position_ms
      : 0;
    const targetPlayerSec = Math.max(0, (seg.end_ms - baseOffsetMs) / 1000);

    if (Number.isFinite(this.videoEl.duration) && targetPlayerSec < this.videoEl.duration - 0.5) {
      this.videoEl.currentTime = targetPlayerSec;
    } else if (this.currentOpts && this.currentSession.hls_session_id) {
      // HLS stream hasn't buffered far enough yet -> jump cleanly via new session at end_ms
      void this.playVideo({
        ...this.currentOpts,
        startPositionMs: seg.end_ms,
      });
      return;
    }

    this.setActiveSkipSegment(null);
    this.showHudToast(
      isAuto
        ? `⏭ ${seg.label || seg.segment_type} automatisch übersprungen`
        : `⏭ ${seg.label || seg.segment_type} übersprungen`,
    );
  }

  private playNextEpisode(): void {
    if (!this.currentOpts?.nextEpisode) return;
    const nxt = this.currentOpts.nextEpisode;
    void this.playVideo({
      fileId: nxt.fileId,
      title: nxt.title,
      subtitle: nxt.subtitle,
      isKidsProfile: this.currentOpts.isKidsProfile,
      onProgressSaved: this.currentOpts.onProgressSaved,
      onParentalBlocked: this.currentOpts.onParentalBlocked,
      onWatchTimerUpdated: this.currentOpts.onWatchTimerUpdated,
    });
  }

  private tryEnterFullscreen(): void {
    // 1. Native Android WebView bridge: handles immersive fullscreen WITHOUT triggering WebChromeClient
    //    `onShowCustomView` (which previously trapped Back and detached the <video> surface mid-load!).
    try {
      const bridge = (window as unknown as LhmcAndroidBridgeGlobal).LHMCAndroid;
      if (bridge?.enterVideoFullscreen) {
        bridge.enterVideoFullscreen();
        this.androidFsActive = true;
        return;
      }
    } catch {
      // ignore outside Android app
    }

    // 2. Skip browser Fullscreen API on LG webOS / Smart TVs (already true 1080p/4K fullscreen app)
    if (document.body.classList.contains('tv-mode')) return;

    const fsDoc = document as Document & {
      webkitFullscreenElement?: Element | null;
    };
    if (fsDoc.fullscreenElement || fsDoc.webkitFullscreenElement) return;

    const el = this.overlayEl as HTMLElement & {
      webkitRequestFullscreen?: () => Promise<void> | void;
    };
    try {
      const p = el.requestFullscreen ? el.requestFullscreen() : el.webkitRequestFullscreen?.();
      if (p && typeof (p as Promise<void>).catch === 'function') {
        (p as Promise<void>).catch(() => {});
      }
    } catch {
      // Some mobile browsers require direct click; silent fallback keeps full-viewport fixed overlay
    }
  }

  private tryExitFullscreen(): void {
    try {
      const bridge = (window as unknown as LhmcAndroidBridgeGlobal).LHMCAndroid;
      if (bridge?.exitVideoFullscreen) {
        bridge.exitVideoFullscreen();
        this.androidFsActive = false;
        return;
      }
    } catch {
      // ignore
    }
    const fsDoc = document as Document & {
      webkitFullscreenElement?: Element | null;
      webkitExitFullscreen?: () => Promise<void> | void;
    };
    try {
      if (fsDoc.fullscreenElement && fsDoc.exitFullscreen) {
        void fsDoc.exitFullscreen().catch(() => {});
      } else if (fsDoc.webkitFullscreenElement && fsDoc.webkitExitFullscreen) {
        void fsDoc.webkitExitFullscreen();
      }
    } catch {
      // ignore
    }
  }

  private toggleFullscreen(): void {
    try {
      const bridge = (window as unknown as LhmcAndroidBridgeGlobal).LHMCAndroid;
      if (bridge?.enterVideoFullscreen && bridge?.exitVideoFullscreen) {
        if (this.androidFsActive) {
          this.tryExitFullscreen();
        } else {
          this.tryEnterFullscreen();
        }
        return;
      }
    } catch {
      // ignore
    }
    const fsDoc = document as Document & { webkitFullscreenElement?: Element | null };
    if (fsDoc.fullscreenElement || fsDoc.webkitFullscreenElement) {
      this.tryExitFullscreen();
    } else {
      this.tryEnterFullscreen();
    }
  }

  private showLoader(msg: string): void {
    if (this.waitingLoaderTimer != null) {
      clearTimeout(this.waitingLoaderTimer);
      this.waitingLoaderTimer = null;
    }
    this.errorBoxEl.classList.add('hidden');
    this.loaderTextEl.textContent = msg;
    this.loaderEl.classList.remove('hidden');
  }

  private hideLoader(): void {
    if (this.waitingLoaderTimer != null) {
      clearTimeout(this.waitingLoaderTimer);
      this.waitingLoaderTimer = null;
    }
    this.loaderEl.classList.add('hidden');
  }

  private showError(msg: string): void {
    this.hideLoader();
    this.tapPlayBtnEl.classList.add('hidden');
    this.errorMsgEl.textContent = msg;
    this.errorBoxEl.classList.remove('hidden');
    this.revealOsd(true);
  }

  public isVideoOpen(): boolean {
    return !this.overlayEl.classList.contains('hidden');
  }

  private attemptPlay(): void {
    const p = this.videoEl.play();
    if (p && typeof p.catch === 'function') {
      p.catch(() => {
        this.hideLoader();
        this.tapPlayBtnEl.classList.remove('hidden');
        this.revealOsd(true);
      });
    }
  }

  public async playVideo(opts: PlayVideoOptions): Promise<void> {
    this.closeAudio();
    this.toggleSettingsPopover(false);
    this.setActiveSkipSegment(null);
    this.currentAnalysis = null;
    this.autoSkippedIds.clear();
    this.osdSeekSegments.innerHTML = '';

    // Open overlay & enter fullscreen SYNCHRONOUSLY inside user's click gesture BEFORE any await!
    this.overlayEl.classList.remove('hidden');
    document.body.classList.add('video-open');
    this.tryEnterFullscreen();
    this.revealOsd(true);

    this.currentOpts = opts;
    this.hlsRecoverAttempts = 0;
    this.titleEl.textContent = opts.subtitle ? `${opts.title} · ${opts.subtitle}` : opts.title;
    this.modeBadgeEl.textContent = 'Verhandle optimales Playback-Profil (Direct Play / Remux / GPU)...';
    this.cropBadgeEl.classList.add('hidden');
    this.errorBoxEl.classList.add('hidden');
    this.tapPlayBtnEl.classList.add('hidden');
    this.showLoader('Bereite Stream vor...');

    if (opts.nextEpisode) {
      this.nextBtnEl.classList.remove('hidden');
    } else {
      this.nextBtnEl.classList.add('hidden');
    }

    await this.teardownStreamOnly();

    let session: PlaybackSessionResponse;
    try {
      session = await api.createPlaybackSession({
        media_file_id: opts.fileId,
        audio_stream_index: opts.audioStreamIndex,
        subtitle_stream_index: opts.subtitleStreamIndex,
        external_subtitle_id: opts.externalSubtitleId,
        start_position_ms: opts.startPositionMs,
      });
    } catch (err) {
      if (err instanceof ParentalBlockedError) {
        this.tryExitFullscreen();
        this.overlayEl.classList.add('hidden');
        document.body.classList.remove('video-open');
        opts.onParentalBlocked?.(err.status);
        return;
      }
      this.showError((err as Error).message || 'Stream konnte nicht initialisiert werden');
      return;
    }

    // Abort cleanly if user already closed overlay while session was negotiating
    if (!this.isVideoOpen()) {
      if (session.hls_session_id) void api.stopHlsSession(session.hls_session_id);
      return;
    }

    this.currentSession = session;
    const modeLabel =
      session.decision.mode === 'direct_play'
        ? '⚡ Direct Play'
        : session.decision.mode === 'direct_stream_remux'
          ? '🔄 Verlustfreier HLS-Remux'
          : `🚀 GPU-Transcode (${session.decision.video_encoder ?? 'x264'})`;
    this.modeBadgeEl.textContent = `${modeLabel} — ${session.decision.reason}`;

    // Populate Audio & Subtitle dropdowns INSIDE the video player settings popover
    this.audioSelectEl.innerHTML = '';
    if (session.decision.audio_tracks.length === 0) {
      this.audioSelectEl.innerHTML = '<option value="">Standard</option>';
    } else {
      for (const t of session.decision.audio_tracks) {
        const opt = document.createElement('option');
        opt.value = String(t.index);
        opt.textContent = `${t.language?.toUpperCase() ?? 'UND'} · ${t.codec_name.toUpperCase()}${t.channels ? ` ${t.channels}ch` : ''}${t.title ? ` (${t.title})` : ''}`;
        if (t.index === session.decision.selected_audio_index) opt.selected = true;
        this.audioSelectEl.appendChild(opt);
      }
    }

    this.subSelectEl.innerHTML = '<option value="off">Aus</option>';
    for (const st of session.decision.subtitle_tracks) {
      const opt = document.createElement('option');
      opt.value = `emb:${st.index}`;
      opt.textContent = `${st.language?.toUpperCase() ?? 'UND'} · ${st.codec_name.toUpperCase()}${st.title ? ` (${st.title})` : ''}`;
      if (st.index === session.decision.selected_subtitle_index) opt.selected = true;
      this.subSelectEl.appendChild(opt);
    }

    // Attach stream (Direct Play OR fMP4 HLS)
    if (session.hls_session_id) {
      this.showLoader('Lade HLS-Segmente...');
      const isNativeIosHls =
        /iphone|ipad|ipod/i.test(navigator.userAgent) &&
        Boolean(this.videoEl.canPlayType('application/vnd.apple.mpegurl'));

      const { default: Hls } = isNativeIosHls
        ? { default: null }
        : await import('hls.js/dist/hls.light.min.mjs');

      if (!isNativeIosHls && Hls && Hls.isSupported()) {
        this.lastVideoTimeUpdateSec = -1;
        this.lastHlsStallKickMs = 0;
        const hls = new Hls({
          enableWorker: true,
          lowLatencyMode: false,
          startPosition: 0,
          maxBufferLength: 30,
          maxMaxBufferLength: 60,
          maxBufferHole: 0.8,
          nudgeOffset: 0.2,
          nudgeMaxRetry: 8,
          manifestLoadingTimeOut: 20000,
          manifestLoadingMaxRetry: 6,
          levelLoadingTimeOut: 20000,
          levelLoadingMaxRetry: 6,
          fragLoadingTimeOut: 25000,
          fragLoadingMaxRetry: 6,
        });
        this.hls = hls;
        hls.loadSource(session.stream_url);
        hls.attachMedia(this.videoEl);
        hls.on(Hls.Events.MANIFEST_PARSED, () => {
          this.attemptPlay();
        });
        hls.on(Hls.Events.ERROR, (_ev, data) => {
          if (!data.fatal) {
            // If playback hits the tail of an open EVENT playlist before EXT-X-TARGETDURATION timer fires,
            // force an immediate playlist refresh so playback resumes in <1s instead of waiting 10-12s!
            if (data.details === 'bufferStalledError' && !this.videoEl.paused) {
              const now = Date.now();
              if (now - this.lastHlsStallKickMs > 1200) {
                this.lastHlsStallKickMs = now;
                try {
                  this.hls?.startLoad();
                } catch {
                  // ignore
                }
              }
            }
            return;
          }
          if (data.type === Hls.ErrorTypes.NETWORK_ERROR && this.hlsRecoverAttempts < 4) {
            this.hlsRecoverAttempts++;
            this.showLoader(`Netzwerk-Neuversuch (${this.hlsRecoverAttempts}/4)...`);
            this.hls?.startLoad();
          } else if (data.type === Hls.ErrorTypes.MEDIA_ERROR && this.hlsRecoverAttempts < 4) {
            this.hlsRecoverAttempts++;
            this.hls?.recoverMediaError();
          } else {
            this.showError(`HLS-Fehler (${data.details || data.type})`);
          }
        });
      } else if (this.videoEl.canPlayType('application/vnd.apple.mpegurl')) {
        this.videoEl.src = session.stream_url;
        this.videoEl.load();
        this.attemptPlay();
      } else {
        this.showError('Dieser Browser unterstützt kein HLS-Streaming.');
      }
    } else {
      this.videoEl.src = session.stream_url;
      if (session.resume_position_ms > 2000) {
        this.videoEl.addEventListener(
          'loadedmetadata',
          () => {
            this.videoEl.currentTime = session.resume_position_ms / 1000;
          },
          { once: true },
        );
      }
      this.attemptPlay();
    }

    this.videoEl.playbackRate = Number(this.videoSpeedSelectEl.value) || 1;
    this.applySelectedSubtitleTrack();
    this.syncVideoVolumeUi();
    this.lastTickAtMs = Date.now();

    // Non-blocking background fetch for Black-Bar Crop (~1.5s) + Intro/Recap/Outro/Credits Skip Segments!
    const targetFileId = session.media_file_id;
    const applyAnalysis = (analysis: VideoAnalysisRecord) => {
      if (this.currentSession?.media_file_id !== targetFileId) return;
      this.currentAnalysis = analysis;
      this.applyVideoAspectTransform();
      this.renderSeekSegments();
      this.checkActiveSkipSegment();
    };
    void api
      .getFileVideoAnalysis(targetFileId)
      .then((analysis) => {
        applyAnalysis(analysis);
        // If slow background segment analysis (audio fingerprint / credits) is still finishing,
        // pick it up silently 7s later without blocking fast crop delivery!
        if (!analysis.segments_analyzed_at) {
          window.setTimeout(() => {
            if (this.currentSession?.media_file_id !== targetFileId) return;
            void api
              .getFileVideoAnalysis(targetFileId)
              .then(applyAnalysis)
              .catch(() => {});
          }, 7000);
        }
      })
      .catch(() => {
        // Optional analysis failure never disrupts playback
      });

    this.progressTimer = window.setInterval(() => {
      if (!this.videoEl.paused) {
        void this.flushVideoProgress(false, false);
      }
    }, 15000);
  }

  private applySelectedSubtitleTrack(): void {
    for (const old of Array.from(this.videoEl.querySelectorAll('track'))) {
      old.remove();
    }
    const val = this.subSelectEl.value;
    if (!this.currentSession || !val || val === 'off') return;

    let vttUrl: string | null = null;
    if (val.startsWith('emb:')) {
      const idx = val.slice(4);
      vttUrl = `/api/v1/media-files/${encodeURIComponent(this.currentSession.media_file_id)}/subtitles/${idx}?format=vtt`;
    } else if (val.startsWith('ext:')) {
      const subId = val.slice(4);
      vttUrl = `/api/v1/subtitles/external/${encodeURIComponent(subId)}?format=vtt`;
    }

    if (vttUrl) {
      const track = document.createElement('track');
      track.kind = 'subtitles';
      track.label = 'Untertitel';
      track.src = vttUrl;
      track.default = true;
      this.videoEl.appendChild(track);
      if (this.videoEl.textTracks[0]) {
        this.videoEl.textTracks[0].mode = 'showing';
      }
    }
  }

  private async flushVideoProgress(completed: boolean, notifyUi = false): Promise<void> {
    if (!this.currentSession) return;
    const posMs = Math.floor(this.getAbsolutePositionSec() * 1000);
    const durMs = Math.floor(this.getEffectiveVideoDurationSec() * 1000);

    const now = Date.now();
    const deltaSecs =
      this.lastTickAtMs > 0 ? Math.min(30, Math.max(0, Math.round((now - this.lastTickAtMs) / 1000))) : 0;
    this.lastTickAtMs = now;

    try {
      await api.saveProgress(this.currentSession.content_hash, {
        position_ms: posMs,
        duration_ms: durMs,
        completed: completed ? true : undefined,
        watched_delta_secs: deltaSecs,
      });
      if (notifyUi) {
        this.currentOpts?.onProgressSaved?.();
      }

      if (deltaSecs > 0 && this.currentOpts?.isKidsProfile) {
        const pStatus = await api.getParentalStatus(getActiveProfileId()).catch(() => null);
        if (pStatus?.is_kids) {
          this.currentOpts?.onWatchTimerUpdated?.();
          if (!pStatus.playback_allowed) {
            const cb = this.currentOpts?.onParentalBlocked;
            await this.closeVideo();
            cb?.(pStatus);
          }
        }
      }
    } catch {
      // keep playback uninterrupted on transient save failure
    }
  }

  private async teardownStreamOnly(): Promise<void> {
    if (this.progressTimer != null) {
      clearInterval(this.progressTimer);
      this.progressTimer = null;
    }
    if (this.osdHideTimer != null) {
      clearTimeout(this.osdHideTimer);
      this.osdHideTimer = null;
    }
    if (this.hls) {
      this.hls.destroy();
      this.hls = null;
    }
    this.videoEl.pause();
    this.videoEl.removeAttribute('src');
    this.videoEl.load();

    if (this.currentSession?.hls_session_id) {
      await api.stopHlsSession(this.currentSession.hls_session_id);
    }
    this.currentSession = null;
    this.hideLoader();
  }

  public async closeVideo(): Promise<void> {
    this.toggleSettingsPopover(false);
    this.setActiveSkipSegment(null);
    await this.flushVideoProgress(false, true);
    await this.teardownStreamOnly();
    this.tryExitFullscreen();
    this.overlayEl.classList.add('hidden');
    document.body.classList.remove('video-open');
  }

  // ==========================================================================
  // PERSISTENT SPOTIFY / DEEZER-STYLE AUDIO PLAYER + FULL NOW-PLAYING VIEW
  // ==========================================================================

  private wireAudioEvents(root: HTMLElement): void {
    const togglePlay = () => {
      if (!this.audioEl.src) return;
      if (this.audioEl.paused) void this.audioEl.play().catch(() => {});
      else this.audioEl.pause();
    };
    const toggleShuffle = () => {
      this.audioShuffle = !this.audioShuffle;
      this.dockShuffleBtn.classList.toggle('active', this.audioShuffle);
      this.npShuffleBtn.classList.toggle('active', this.audioShuffle);
    };
    const cycleRepeat = () => {
      this.audioRepeat =
        this.audioRepeat === 'off' ? 'all' : this.audioRepeat === 'all' ? 'one' : 'off';
      const iconHtml = this.audioRepeat === 'one' ? SVG_ICONS.repeatOne : SVG_ICONS.repeat;
      const active = this.audioRepeat !== 'off';
      this.dockRepeatBtn.innerHTML = iconHtml;
      this.npRepeatBtn.innerHTML = iconHtml;
      this.dockRepeatBtn.classList.toggle('active', active);
      this.npRepeatBtn.classList.toggle('active', active);
    };
    const setSpeed = (val: string) => {
      const rate = Number(val) || 1;
      this.audioEl.playbackRate = rate;
      this.dockSpeedEl.value = val;
      this.npSpeedEl.value = val;
    };
    const setVolume = (val: string) => {
      const v = Number(val);
      if (!Number.isFinite(v)) return;
      this.audioEl.volume = v;
      this.dockVolEl.value = val;
      this.npVolEl.value = val;
      try {
        localStorage.setItem(VOLUME_STORAGE_KEY, String(v));
      } catch {
        // ignore
      }
    };

    root.querySelector('#ad-open-np')!.addEventListener('click', () => this.openNowPlaying());
    root.querySelector('#ad-expand')!.addEventListener('click', () => this.openNowPlaying());
    root.querySelector('#np-minimize')!.addEventListener('click', () => this.closeNowPlaying());
    root.querySelector('#ad-close')!.addEventListener('click', () => this.closeAudio());

    this.npGoArtistBtn.addEventListener('click', () => {
      const cur = this.audioQueue[this.audioIndex];
      if (cur && this.onOpenArtistCb) {
        this.closeNowPlaying();
        this.onOpenArtistCb(cur.mediaItemId);
      }
    });

    this.dockPlayBtn.addEventListener('click', togglePlay);
    this.npPlayBtn.addEventListener('click', togglePlay);
    root.querySelector('#ad-prev')!.addEventListener('click', () => this.stepAudio(-1));
    root.querySelector('#ad-next')!.addEventListener('click', () => this.stepAudio(1));
    root.querySelector('#np-prev')!.addEventListener('click', () => this.stepAudio(-1));
    root.querySelector('#np-next')!.addEventListener('click', () => this.stepAudio(1));
    this.dockShuffleBtn.addEventListener('click', toggleShuffle);
    this.npShuffleBtn.addEventListener('click', toggleShuffle);
    this.dockRepeatBtn.addEventListener('click', cycleRepeat);
    this.npRepeatBtn.addEventListener('click', cycleRepeat);

    this.dockSpeedEl.addEventListener('change', () => setSpeed(this.dockSpeedEl.value));
    this.npSpeedEl.addEventListener('change', () => setSpeed(this.npSpeedEl.value));
    this.dockVolEl.addEventListener('input', () => setVolume(this.dockVolEl.value));
    this.npVolEl.addEventListener('input', () => setVolume(this.npVolEl.value));

    const bindSeek = (el: HTMLInputElement) => {
      el.addEventListener('input', () => {
        this.isSeekingAudio = true;
        const pct = Number(el.value) / 1000;
        if (Number.isFinite(this.audioEl.duration) && this.audioEl.duration > 0) {
          const t = fmtClock(this.audioEl.duration * pct);
          this.dockTimeCur.textContent = t;
          this.npTimeCur.textContent = t;
        }
      });
      el.addEventListener('change', () => {
        const pct = Number(el.value) / 1000;
        this.isSeekingAudio = false;
        if (Number.isFinite(this.audioEl.duration) && this.audioEl.duration > 0) {
          this.audioEl.currentTime = this.audioEl.duration * pct;
        }
      });
    };
    bindSeek(this.dockSeekEl);
    bindSeek(this.npSeekEl);

    this.audioEl.addEventListener('play', () => {
      this.dockPlayBtn.innerHTML = SVG_ICONS.pause;
      this.npPlayBtn.innerHTML = SVG_ICONS.pause;
      this.emitAudioState();
    });
    this.audioEl.addEventListener('pause', () => {
      this.dockPlayBtn.innerHTML = SVG_ICONS.play;
      this.npPlayBtn.innerHTML = SVG_ICONS.play;
      this.emitAudioState();
      void this.flushAudioProgress(false);
    });
    this.audioEl.addEventListener('timeupdate', () => this.updateAudioSeekUi());
    this.audioEl.addEventListener('loadedmetadata', () => this.updateAudioSeekUi());
    this.audioEl.addEventListener('ended', () => {
      void this.flushAudioProgress(true);
      if (this.audioRepeat === 'one') {
        this.audioEl.currentTime = 0;
        void this.audioEl.play().catch(() => {});
        return;
      }
      this.stepAudio(1);
    });
  }

  public onAudioStateChange(listener: (st: AudioNowPlayingState) => void): () => void {
    this.audioListeners.push(listener);
    return () => {
      this.audioListeners = this.audioListeners.filter((l) => l !== listener);
    };
  }

  public getAudioState(): AudioNowPlayingState {
    const cur = this.audioQueue[this.audioIndex];
    if (!cur || this.audioDockEl.classList.contains('hidden')) {
      return {
        active: false,
        playing: false,
        fileId: null,
        mediaItemId: null,
        trackTitle: '',
        artist: '',
        album: '',
        genre: '',
      };
    }
    return {
      active: true,
      playing: !this.audioEl.paused,
      fileId: cur.file.id,
      mediaItemId: cur.mediaItemId,
      trackTitle: cur.trackTitle,
      artist: cur.artist || cur.albumTitle,
      album: cur.album || cur.albumTitle,
      genre: cur.genre || '',
    };
  }

  private emitAudioState(): void {
    const st = this.getAudioState();
    for (const cb of this.audioListeners) {
      try {
        cb(st);
      } catch {
        // ignore listener errors
      }
    }
  }

  public isNowPlayingOpen(): boolean {
    return !this.nowPlayingEl.classList.contains('hidden');
  }

  public openNowPlaying(): void {
    if (this.audioQueue.length === 0 || this.audioIndex < 0) return;
    this.nowPlayingEl.classList.remove('hidden');
    document.body.classList.add('music-np-open');
    this.renderNowPlayingQueue();
    focusFirstInActiveView('#np-play, #np-minimize');
  }

  public closeNowPlaying(): void {
    this.nowPlayingEl.classList.add('hidden');
    document.body.classList.remove('music-np-open');
  }

  public toggleCurrentAudioPlayPause(): void {
    if (!this.audioEl.src) return;
    if (this.audioEl.paused) void this.audioEl.play().catch(() => {});
    else this.audioEl.pause();
  }

  public async playAudioQueue(
    files: MediaFileRecord[],
    startIndex: number,
    albumTitle: string,
    artist?: string | null,
    opts?: AudioQueueMetaOptions,
  ): Promise<void> {
    if (opts?.isKidsProfile) {
      const pStatus = await api.getParentalStatus(getActiveProfileId()).catch(() => null);
      if (pStatus && !pStatus.playback_allowed) {
        opts.onParentalBlocked?.(pStatus);
        return;
      }
    }
    if (opts?.onOpenArtist) {
      this.onOpenArtistCb = opts.onOpenArtist;
    }
    const mediaItemId = opts?.mediaItemId ?? files[0]?.media_item_id ?? '';
    const itemUpdatedAt = opts?.itemUpdatedAt ?? 0;

    this.audioQueue = files.map((file) => {
      const meta = parseMusicFileMeta(file);
      const trackTitle = meta.title || file.file_name.replace(/\.[^.]+$/, '');
      return {
        file,
        mediaItemId: file.media_item_id || mediaItemId,
        itemUpdatedAt,
        albumTitle,
        artist: meta.artist || artist || albumTitle,
        trackTitle,
        album: meta.album || null,
        genre: meta.genre || null,
        year: meta.year || null,
        hasEmbeddedCover: Boolean(meta.has_cover),
      };
    });
    this.audioIndex = Math.max(0, Math.min(startIndex, files.length - 1));
    this.loadCurrentAudioTrack();
    if (opts?.openNowPlaying) {
      this.openNowPlaying();
    }
  }

  private applyAudioArtwork(item: AudioQueueItem): void {
    const dockPrimary = item.hasEmbeddedCover
      ? previewUrl(item.file.id, 240)
      : artworkUrl(item.mediaItemId, 'poster', item.itemUpdatedAt, 240);
    const dockFallback = item.hasEmbeddedCover
      ? artworkUrl(item.mediaItemId, 'poster', item.itemUpdatedAt, 240)
      : previewUrl(item.file.id, 240);

    const npPrimary = item.hasEmbeddedCover
      ? previewUrl(item.file.id, 800)
      : artworkUrl(item.mediaItemId, 'poster', item.itemUpdatedAt, 800);
    const npFallback = item.hasEmbeddedCover
      ? artworkUrl(item.mediaItemId, 'poster', item.itemUpdatedAt, 800)
      : previewUrl(item.file.id, 800);

    const hue = hashHue(item.album || item.artist || item.trackTitle);

    this.dockCoverFallback.style.background = `linear-gradient(145deg, ${hue}, #0d1018)`;
    this.npCoverFallback.style.background = `linear-gradient(145deg, ${hue}, #0d1018)`;

    const loadInto = (
      img: HTMLImageElement,
      fb: HTMLElement,
      primaryUrl: string,
      fallbackUrl: string,
      setBackdrop: boolean,
    ) => {
      let triedFallback = false;
      img.classList.add('hidden');
      fb.classList.remove('hidden');
      img.onload = () => {
        img.classList.remove('hidden');
        fb.classList.add('hidden');
        if (setBackdrop) {
          this.npBgEl.style.backgroundImage = `url("${img.src}")`;
        }
      };
      img.onerror = () => {
        if (!triedFallback && fallbackUrl && fallbackUrl !== img.src) {
          triedFallback = true;
          img.src = fallbackUrl;
        } else {
          img.classList.add('hidden');
          fb.classList.remove('hidden');
          if (setBackdrop) {
            this.npBgEl.style.backgroundImage = 'none';
            this.npBgEl.style.background = `radial-gradient(circle at 30% 25%, ${hue}, #050507 75%)`;
          }
        }
      };
      img.src = primaryUrl;
    };

    loadInto(this.dockCoverImg, this.dockCoverFallback, dockPrimary, dockFallback, false);
    loadInto(this.npCoverImg, this.npCoverFallback, npPrimary, npFallback, true);
  }

  private loadCurrentAudioTrack(): void {
    const item = this.audioQueue[this.audioIndex];
    if (!item) return;

    this.audioDockEl.classList.remove('hidden');
    document.body.classList.add('audio-active');

    const artistText = item.artist || item.albumTitle;
    const subParts = [artistText, item.album && item.album !== artistText ? item.album : null, item.genre]
      .filter(Boolean)
      .join(' · ');

    this.dockTitleEl.textContent = item.trackTitle;
    this.dockSubEl.textContent = subParts;

    this.npTitleEl.textContent = item.trackTitle;
    this.npArtistEl.textContent = artistText;
    this.npAlbumEl.textContent = item.album ? `💿 ${item.album}` : '';
    const badges: string[] = [];
    if (item.genre) badges.push(`<span class="badge">${esc(item.genre)}</span>`);
    if (item.year) badges.push(`<span class="badge">${item.year}</span>`);
    badges.push(`<span class="badge">${esc(item.file.extension.toUpperCase())}</span>`);
    this.npMetaBadgesEl.innerHTML = badges.join('');

    this.npGoArtistBtn.classList.toggle('hidden', !this.onOpenArtistCb || !item.mediaItemId);
    this.applyAudioArtwork(item);

    // MediaSession API (OS lockscreen / Bluetooth / Mobile media notification cover)
    try {
      if ('mediaSession' in navigator && typeof MediaMetadata !== 'undefined') {
        const artSrc = item.hasEmbeddedCover
          ? previewUrl(item.file.id, 800)
          : artworkUrl(item.mediaItemId, 'poster', item.itemUpdatedAt, 800);
        navigator.mediaSession.metadata = new MediaMetadata({
          title: item.trackTitle,
          artist: artistText,
          album: item.album || item.albumTitle,
          artwork: [{ src: artSrc, sizes: '512x512', type: 'image/jpeg' }],
        });
        navigator.mediaSession.setActionHandler('previoustrack', () => this.stepAudio(-1));
        navigator.mediaSession.setActionHandler('nexttrack', () => this.stepAudio(1));
      }
    } catch {
      // ignore on older browsers (Chrome 53)
    }

    this.audioEl.src = streamUrl(item.file.id);
    this.audioEl.playbackRate = Number(this.dockSpeedEl.value) || 1;
    void this.audioEl.play().catch(() => {});

    this.renderNowPlayingQueue();
    this.emitAudioState();

    if (this.audioProgressTimer != null) clearInterval(this.audioProgressTimer);
    this.audioProgressTimer = window.setInterval(() => {
      if (!this.audioEl.paused) void this.flushAudioProgress(false);
    }, 8000);
  }

  private renderNowPlayingQueue(): void {
    const countEl = document.getElementById('np-queue-count');
    if (countEl) countEl.textContent = String(this.audioQueue.length);
    if (this.nowPlayingEl.classList.contains('hidden')) return;

    this.npQueueEl.innerHTML = this.audioQueue
      .map((q, idx) => {
        const isCur = idx === this.audioIndex;
        const sub = [q.album, q.genre, q.file.duration_ms ? formatDuration(q.file.duration_ms) : '']
          .filter(Boolean)
          .join(' · ');
        return `
          <button type="button" class="np-queue-row${isCur ? ' active' : ''}" data-np-idx="${idx}" data-focusable>
            <span class="np-q-num">${isCur ? '♫' : String(idx + 1)}</span>
            <span class="np-q-info">
              <span class="np-q-title">${esc(q.trackTitle)}</span>
              ${sub ? `<span class="np-q-sub">${esc(sub)}</span>` : ''}
            </span>
          </button>
        `;
      })
      .join('');

    this.npQueueEl.querySelectorAll<HTMLButtonElement>('[data-np-idx]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const idx = Number(btn.dataset.npIdx);
        if (idx >= 0 && idx < this.audioQueue.length) {
          this.audioIndex = idx;
          this.loadCurrentAudioTrack();
        }
      });
    });

    const activeRow = this.npQueueEl.querySelector<HTMLElement>('.np-queue-row.active');
    if (activeRow) {
      activeRow.scrollIntoView({ block: 'nearest' });
    }
  }

  private updateAudioSeekUi(): void {
    const dur = Number.isFinite(this.audioEl.duration) ? this.audioEl.duration : 0;
    const cur = this.audioEl.currentTime || 0;
    const durTxt = fmtClock(dur);
    this.dockTimeDur.textContent = durTxt;
    this.npTimeDur.textContent = durTxt;
    if (!this.isSeekingAudio) {
      const curTxt = fmtClock(cur);
      this.dockTimeCur.textContent = curTxt;
      this.npTimeCur.textContent = curTxt;
      const val = dur > 0 ? String(Math.round((cur / dur) * 1000)) : '0';
      this.dockSeekEl.value = val;
      this.npSeekEl.value = val;
    }
  }

  private stepAudio(delta: number): void {
    if (this.audioQueue.length === 0) return;
    if (this.audioShuffle && delta > 0 && this.audioQueue.length > 1) {
      let next = this.audioIndex;
      while (next === this.audioIndex) {
        next = Math.floor(Math.random() * this.audioQueue.length);
      }
      this.audioIndex = next;
      this.loadCurrentAudioTrack();
      return;
    }
    let next = this.audioIndex + delta;
    if (next >= this.audioQueue.length) {
      if (this.audioRepeat === 'all') next = 0;
      else return;
    } else if (next < 0) {
      if (this.audioRepeat === 'all') next = this.audioQueue.length - 1;
      else return;
    }
    this.audioIndex = next;
    this.loadCurrentAudioTrack();
  }

  private async flushAudioProgress(completed: boolean): Promise<void> {
    const item = this.audioQueue[this.audioIndex];
    if (!item) return;
    const posMs = Math.floor(this.audioEl.currentTime * 1000);
    const durMs = Number.isFinite(this.audioEl.duration)
      ? Math.floor(this.audioEl.duration * 1000)
      : 0;
    try {
      await api.saveProgress(item.file.content_hash, {
        position_ms: posMs,
        duration_ms: durMs,
        completed: completed ? true : undefined,
      });
    } catch {
      // ignore transient error
    }
  }

  public closeAudio(): void {
    if (this.audioProgressTimer != null) {
      clearInterval(this.audioProgressTimer);
      this.audioProgressTimer = null;
    }
    this.audioEl.pause();
    this.audioEl.removeAttribute('src');
    this.audioDockEl.classList.add('hidden');
    this.closeNowPlaying();
    document.body.classList.remove('audio-active');
    this.emitAudioState();
  }
}
