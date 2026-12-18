import './styles.css';
import {
  api,
  artworkUrl,
  getActiveProfileId,
  hasSelectedProfileOnDevice,
  previewUrl,
  setActiveProfileId,
  streamUrl,
} from './api';
import { openAccountModal, openParentalLockModal, openProfileGate } from './accounts_ui';
import { letterBucket, mountAzRail, type AzRailHandle } from './az_rail';
import {
  openBookGroupModal,
  openFranchiseModal,
  renderEpisodeRowHtml,
  renderPlaylistsTab,
} from './franchise_ui';
import { parseMusicFileMeta, UniversalPlayerController } from './player';
import { focusFirstInActiveView, initSpatialNavigation } from './spatial';
import {
  bindImageFallbacks,
  esc,
  formatBytes,
  formatDuration,
  hashHue,
  safeCssColor,
} from './utils';
import type {
  ArtworkJobStatus,
  ArtworkKindCoverage,
  BookCatalogEntry,
  BookGroupSummary,
  ContinueWatchingItem,
  FranchiseSummary,
  GenreCount,
  GroupedBookCatalogResponse,
  HomeShelves,
  KidsParentalStatus,
  LibraryStats,
  LiveSourceScanProgress,
  MediaFileRecord,
  MediaItemDetail,
  MediaItemSummary,
  MediaKind,
  MemberRatingInput,
  MusicAlbumSummary,
  PairingInfo,
  ParentalPinState,
  ProfilePlaylistsResponse,
  ProfileRatingEntry,
  ProfileRecord,
  ProfileRef,
  ServerCapabilities,
  StorageSource,
} from './types';

type TabKey = 'home' | 'playlists' | MediaKind | 'sources';

const TABS: { key: TabKey; label: string }[] = [
  { key: 'home', label: 'Start' },
  { key: 'playlists', label: '★ Listen' },
  { key: 'movie', label: 'Filme' },
  { key: 'series', label: 'Serien' },
  { key: 'anime', label: 'Anime' },
  { key: 'music', label: 'Musik' },
  { key: 'music_video', label: 'Musikvideos' },
  { key: 'book', label: 'Bücher' },
  { key: 'audiobook', label: 'Hörbücher' },
  { key: 'photo', label: 'Fotos' },
  { key: 'home_video', label: 'Videos' },
  { key: 'audio', label: 'Audio' },
  { key: 'sources', label: 'Server' },
];

const KIND_LABELS: Record<MediaKind, string> = {
  movie: 'Film',
  series: 'Serie',
  anime: 'Anime',
  music: 'Musik',
  music_video: 'Musikvideo',
  book: 'Buch',
  audiobook: 'Hörbuch',
  photo: 'Foto-Album',
  home_video: 'Videos',
  audio: 'Audio',
};

const state = {
  tab: 'home' as TabKey,
  searchQuery: '',
  minRating: 0,
  favoriteOnly: false,
  hideOffline: false,
  groupFranchises: true,
  bookGroupMode: 'series' as 'series' | 'author' | 'none',
  musicViewMode: 'artists' as 'artists' | 'albums',
  selectedGenreByTab: {} as Record<string, string>,
  genresByKind: {} as Record<string, GenreCount[]>,
  musicAlbums: [] as MusicAlbumSummary[],
  artistTrackSort: 'album' as 'album' | 'genre' | 'title_asc' | 'year_desc',
  artistTrackGenre: '',
  artistFocusAlbum: null as string | null,
  sortMode: 'default',
  tvMode: false,

  profiles: [] as ProfileRecord[],
  pinState: {
    pin_configured: false,
    has_kids_profiles: false,
    pin_required_for_adults: false,
  } as ParentalPinState,
  kidsStatus: null as KidsParentalStatus | null,
  playlistsData: null as ProfilePlaylistsResponse | null,
  franchises: [] as FranchiseSummary[],
  bookCatalog: null as GroupedBookCatalogResponse | null,
  bookCatalogEntries: [] as BookCatalogEntry[],

  home: null as HomeShelves | null,
  stats: null as LibraryStats | null,
  scanStatus: [] as LiveSourceScanProgress[],
  artworkJob: null as ArtworkJobStatus | null,
  artworkCoverage: [] as ArtworkKindCoverage[],
  selectedCoverKinds: ['movie', 'series', 'anime', 'music', 'book', 'audiobook'] as string[],
  embedAudioTagsChecked: true,
  catalogItems: [] as MediaItemSummary[],
  sources: [] as StorageSource[],
  serverInfo: null as PairingInfo | null,
  capabilities: null as ServerCapabilities | null,

  openDetail: null as MediaItemDetail | null,
  openFranchiseKey: null as string | null,
  selectedSeasonIdx: 0,

  lightboxFiles: [] as MediaFileRecord[],
  lightboxIndex: -1,
};

function getActiveProfile(): ProfileRecord | undefined {
  const id = getActiveProfileId();
  return state.profiles.find((p) => p.id === id) ?? state.profiles[0];
}

function getAccountCallbacks() {
  return {
    getProfiles: () => state.profiles,
    getPinState: () => state.pinState,
    reloadProfilesAndView: async () => {
      await loadProfilesState();
      await refreshCurrentView();
    },
    showToast,
  };
}

let activeEpubReaderClose: (() => void) | null = null;

async function launchBookReader(opts: {
  fileId: string;
  contentHash: string;
  title: string;
  author?: string | null;
  fileName?: string | null;
  initialLocator?: string | null;
}): Promise<void> {
  const mod = await import('./epub_reader');
  activeEpubReaderClose = () => {
    if (mod.isEpubReaderOpen()) {
      mod.closeEpubReader();
    }
  };
  await mod.openEpubReader({
    ...opts,
    onProgressSaved: () => void refreshCurrentView(),
    showToast,
  });
}

function getFranchiseCallbacks() {
  return {
    player,
    getProfiles: () => state.profiles,
    getActiveProfile,
    openMediaDetail,
    openBookReader: launchBookReader,
    closeDetail,
    refreshCurrentView,
    showToast,
    onParentalBlocked: (st: KidsParentalStatus) => openParentalLockModal(st, getAccountCallbacks()),
    onWatchTimerUpdated: () => void refreshKidsTimerPill(),
  };
}

let player!: UniversalPlayerController;
let toastTimer: number | null = null;
let activeGridObserver: IntersectionObserver | null = null;
let activePhotoObserver: IntersectionObserver | null = null;
let activePageAzRail: AzRailHandle | null = null;
let activeModalAzRail: AzRailHandle | null = null;

function destroyPageAzRail(): void {
  if (activePageAzRail) {
    activePageAzRail.destroy();
    activePageAzRail = null;
  }
  document.getElementById('main-content')?.classList.remove('has-az-rail');
}

function destroyModalAzRail(): void {
  if (activeModalAzRail) {
    activeModalAzRail.destroy();
    activeModalAzRail = null;
  }
}

function disconnectPhotoObserver(): void {
  if (activePhotoObserver) {
    activePhotoObserver.disconnect();
    activePhotoObserver = null;
  }
}

function disconnectGridObserver(): void {
  if (activeGridObserver) {
    activeGridObserver.disconnect();
    activeGridObserver = null;
  }
  destroyPageAzRail();
}

/**
 * Seamlessly renders ALL entries (3,800+ music artists, 5,600+ book series, 14,694 books)
 * with ZERO "Mehr laden" buttons — first 180 render instantly, rest auto-append smoothly
 * well before the user reaches the fold, plus vertical right-edge A–Z scrollbar scrubbing!
 */
function mountAutoScrollGrid<T>(opts: {
  gridEl: HTMLElement;
  sentinelEl: HTMLElement;
  azBarEl?: HTMLElement | null;
  items: T[];
  getTitle: (item: T) => string;
  renderCard: (item: T) => string;
  showAzBar: boolean;
}): void {
  disconnectGridObserver();
  const { gridEl, sentinelEl, items, getTitle, renderCard, showAzBar } = opts;
  const CHUNK = 180;
  let rendered = 0;

  const renderUpTo = (targetCount: number) => {
    const end = Math.min(items.length, Math.max(rendered, targetCount));
    if (end <= rendered) return;
    const fragWrap = document.createElement('div');
    let html = '';
    for (let i = rendered; i < end; i++) {
      html += renderCard(items[i]);
    }
    fragWrap.innerHTML = html;
    bindImageFallbacks(fragWrap);
    wireCardEvents(fragWrap);
    const frag = document.createDocumentFragment();
    while (fragWrap.firstChild) frag.appendChild(fragWrap.firstChild);
    gridEl.appendChild(frag);
    rendered = end;
    if (rendered >= items.length && activeGridObserver) {
      activeGridObserver.disconnect();
      activeGridObserver = null;
    }
  };

  renderUpTo(CHUNK);

  if (items.length > CHUNK) {
    activeGridObserver = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          renderUpTo(rendered + CHUNK);
        }
      },
      { rootMargin: '1400px 0px' },
    );
    activeGridObserver.observe(sentinelEl);
  }

  if (showAzBar && items.length >= 16) {
    const firstIndexByLetter = new Map<string, number>();
    for (let i = 0; i < items.length; i++) {
      const b = letterBucket(getTitle(items[i]));
      if (!firstIndexByLetter.has(b)) firstIndexByLetter.set(b, i);
    }
    if (firstIndexByLetter.size >= 2) {
      document.getElementById('main-content')?.classList.add('has-az-rail');
      activePageAzRail = mountAzRail({
        firstIndexByLetter,
        totalItems: items.length,
        onJumpToIndex: (idx, instant) => {
          renderUpTo(idx + CHUNK);
          const targetCard = gridEl.children[idx] as HTMLElement | undefined;
          if (!targetCard) return;
          if (instant || !('scrollBehavior' in document.documentElement.style)) {
            const top = targetCard.getBoundingClientRect().top + window.scrollY - 96;
            window.scrollTo(0, Math.max(0, top));
          } else {
            targetCard.scrollIntoView({ behavior: 'smooth', block: 'start' });
          }
        },
        getCurrentVisibleLetter: () => {
          const children = gridEl.children;
          if (children.length === 0) return null;
          // Binary search first card whose bottom is below top viewport edge
          let lo = 0;
          let hi = children.length - 1;
          while (lo < hi) {
            const mid = (lo + hi) >> 1;
            const r = (children[mid] as HTMLElement).getBoundingClientRect();
            if (r.bottom < 120) lo = mid + 1;
            else hi = mid;
          }
          const item = items[lo];
          return item ? letterBucket(getTitle(item)) : null;
        },
      });
    }
  }
}

function showToast(msg: string): void {
  const el = document.getElementById('toast');
  if (!el) return;
  el.textContent = msg;
  el.classList.remove('hidden');
  if (toastTimer != null) clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => el.classList.add('hidden'), 3200);
}

// ============================================================================
// SHELL INITIALIZATION
// ============================================================================
function buildShellMarkup(): string {
  return `
    <header class="topbar">
      <button id="brand-btn" class="brand" data-focusable title="Zur Startseite">
        <img class="brand-logo" src="/logo-mark.png" alt="LHMC" />
        <span class="brand-text">LHMC</span>
      </button>
      <nav id="nav-tabs" class="nav-tabs" aria-label="Medienbereiche"></nav>
      <div class="topbar-right">
        <button id="scan-status-pill" class="pill-btn scan-pill hidden" data-focusable title="Aktiver Bibliotheks-Scan"></button>
        <button id="cover-status-pill" class="pill-btn cover-pill hidden" data-focusable title="Aktiver Cover-Art-Download"></button>
        <button id="kids-timer-pill" class="pill-btn kids-timer-pill hidden" data-focusable title="Verbleibende Kinder-Watchtime heute"></button>
        <div id="search-box" class="search-box">
          <button id="search-toggle" class="icon-pill-btn" data-focusable aria-label="Suche öffnen" title="Suche">
            <svg class="topbar-icon-svg" viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <circle cx="11" cy="11" r="7.5"></circle>
              <line x1="20" y1="20" x2="16.4" y2="16.4"></line>
            </svg>
            <span class="icon-btn-tooltip">Suche</span>
          </button>
          <div class="search-popover">
            <input id="global-search" class="search-input" type="search" placeholder="Suche..." aria-label="Suchen" />
            <button id="search-clear" class="search-clear" title="Suche schließen / leeren" aria-label="Suche schließen">✕</button>
          </div>
        </div>
        <button id="tv-mode-btn" class="icon-pill-btn" data-focusable aria-label="10-Foot Smart-TV Modus umschalten" title="TV-Modus">
          <span class="icon-pill-emoji" aria-hidden="true">📺</span>
          <span class="icon-btn-tooltip">TV-Modus</span>
        </button>
        <button id="profile-pill" class="profile-pill" data-focusable title="Profil & Gemeinsam Schauen wechseln">
          <span class="profile-avatar-sm" style="background:#e50914">🎬</span>
          <span class="profile-pill-name">Basti</span>
          <span style="opacity:0.65;font-size:0.68rem">▼</span>
        </button>
      </div>
    </header>

    <main id="main-content" class="main-content"></main>

    <div id="detail-backdrop" class="detail-backdrop hidden">
      <div id="detail-panel" class="detail-panel"></div>
    </div>

    <div id="profile-gate" class="profile-gate hidden" role="dialog" aria-modal="true" aria-label="Wer schaut heute?"></div>

    <div id="account-backdrop" class="detail-backdrop hidden" style="z-index:540">
      <div id="account-panel" class="detail-panel account-panel"></div>
    </div>

    <div id="pin-backdrop" class="detail-backdrop hidden" style="z-index:550">
      <div id="pin-panel" class="detail-panel pin-panel"></div>
    </div>

    <div id="lightbox-overlay" class="lightbox-overlay hidden">
      <div class="lightbox-bar">
        <div>
          <div id="lb-title" style="font-weight:700;font-size:0.95rem"></div>
          <div id="lb-meta" style="font-size:0.78rem;color:#a5adbe"></div>
        </div>
        <div style="display:flex;gap:10px;align-items:center">
          <a id="lb-download" class="pill-btn" download data-focusable>⬇ Original laden</a>
          <button id="lb-close" class="pill-btn" data-focusable>✕ Schließen</button>
        </div>
      </div>
      <div class="lightbox-stage">
        <button id="lb-prev" class="lightbox-nav prev" data-focusable>‹</button>
        <img id="lb-img" alt="Foto-Vorschau" />
        <button id="lb-next" class="lightbox-nav next" data-focusable>›</button>
      </div>
    </div>

    <div id="tv-remote-hint" class="tv-remote-hint" aria-hidden="true">
      <span>▲▼◀▶ Navigieren</span>
      <span>OK Öffnen</span>
      <span>Zurück</span>
    </div>

    <div id="toast" class="toast hidden"></div>
  `;
}

function isSmartTvUserAgent(): boolean {
  const ua = navigator.userAgent.toLowerCase();
  const tokens = ['web0s', 'webos', 'tizen', 'smarttv', 'smart-tv', 'netcast', 'googletv', 'android tv', 'aft'];
  return tokens.some((tok) => ua.includes(tok));
}

function initTvModeControls(): void {
  const tvQuery = new URLSearchParams(window.location.search).get('tv');
  if (tvQuery === '1' || isSmartTvUserAgent() || localStorage.getItem('lhmc_tv_mode') === '1') {
    state.tvMode = true;
    document.documentElement.classList.add('tv-mode');
    document.body.classList.add('tv-mode', 'dpad-active', 'hide-tv-cursor');
  }

  const tvBtn = document.getElementById('tv-mode-btn')!;
  const syncTvBtn = () => {
    tvBtn.classList.toggle('active', state.tvMode);
    document.documentElement.classList.toggle('tv-mode', state.tvMode);
    document.body.classList.toggle('tv-mode', state.tvMode);
    if (state.tvMode) {
      document.body.classList.add('dpad-active', 'hide-tv-cursor');
      focusFirstInActiveView();
    } else {
      document.body.classList.remove('hide-tv-cursor');
    }
  };
  syncTvBtn();
  tvBtn.addEventListener('click', () => {
    state.tvMode = !state.tvMode;
    try {
      if (state.tvMode) localStorage.setItem('lhmc_tv_mode', '1');
      else localStorage.removeItem('lhmc_tv_mode');
    } catch {
      // ignore storage errors
    }
    syncTvBtn();
    showToast(
      state.tvMode
        ? '10-Foot TV-Modus aktiv (Pfeiltasten springen von Element zu Element)'
        : 'Desktop-Modus aktiv',
    );
  });
}

function initTopbarSearch(): { openSearch: () => void; closeSearch: (clearQuery: boolean) => void; isOpen: () => boolean } {
  const searchBox = document.getElementById('search-box')!;
  const searchToggle = document.getElementById('search-toggle')!;
  const searchInput = document.getElementById('global-search') as HTMLInputElement;
  const searchClear = document.getElementById('search-clear')!;
  let searchTimer: number | null = null;

  const openSearch = () => {
    searchBox.classList.add('search-open');
    setTimeout(() => {
      searchInput.focus();
      searchInput.select();
    }, 20);
  };

  const closeSearch = (clearQuery: boolean) => {
    searchBox.classList.remove('search-open');
    searchInput.blur();
    if (!clearQuery) return;
    const hadQuery = state.searchQuery.length > 0 || searchInput.value.length > 0;
    searchInput.value = '';
    state.searchQuery = '';
    searchToggle.classList.remove('has-query');
    if (hadQuery) void refreshCurrentView();
  };

  searchToggle.addEventListener('click', () => {
    if (searchBox.classList.contains('search-open')) closeSearch(false);
    else openSearch();
  });

  searchInput.addEventListener('input', () => {
    state.searchQuery = searchInput.value.trim();
    searchToggle.classList.toggle('has-query', state.searchQuery.length > 0);
    if (searchTimer != null) clearTimeout(searchTimer);
    searchTimer = window.setTimeout(() => {
      if (state.searchQuery.length > 0 && state.tab === 'sources') state.tab = 'home';
      void refreshCurrentView();
    }, 220);
  });

  searchInput.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' || e.keyCode === 461) {
      e.preventDefault();
      closeSearch(false);
    } else if (e.key === 'Enter' || e.keyCode === 13) {
      closeSearch(false);
    }
  });

  searchClear.addEventListener('click', () => closeSearch(true));
  document.addEventListener('click', (e) => {
    if (searchBox.classList.contains('search-open') && !searchBox.contains(e.target as Node)) {
      closeSearch(false);
    }
  });

  window.addEventListener('keydown', (e) => {
    if (e.key === '/' && document.activeElement !== searchInput && !player.isVideoOpen()) {
      e.preventDefault();
      openSearch();
    }
    if (!document.getElementById('lightbox-overlay')!.classList.contains('hidden')) {
      if (e.key === 'ArrowLeft') stepLightbox(-1);
      else if (e.key === 'ArrowRight') stepLightbox(1);
    }
  });

  return { openSearch, closeSearch, isOpen: () => searchBox.classList.contains('search-open') };
}

function handleSpatialBackNavigation(searchCtrl: { closeSearch: (clearQuery: boolean) => void; isOpen: () => boolean }): boolean {
  if (document.getElementById('epub-reader-overlay')) {
    activeEpubReaderClose?.();
    return true;
  }
  if (player.isVideoOpen()) {
    void player.closeVideo();
    return true;
  }
  if (player.isNowPlayingOpen()) {
    player.closeNowPlaying();
    return true;
  }
  for (const id of ['pin-backdrop', 'account-backdrop']) {
    const el = document.getElementById(id)!;
    if (!el.classList.contains('hidden')) {
      el.classList.add('hidden');
      return true;
    }
  }
  if (!document.getElementById('lightbox-overlay')!.classList.contains('hidden')) {
    closeLightbox();
    return true;
  }
  if (searchCtrl.isOpen()) {
    searchCtrl.closeSearch(false);
    return true;
  }
  if (state.openDetail || state.openFranchiseKey) {
    closeDetail();
    return true;
  }
  if (state.tab !== 'home') {
    void navigateTo('home');
    return true;
  }
  return false;
}

function mountShell(): void {
  const app = document.getElementById('app')!;
  app.innerHTML = buildShellMarkup();
  player = new UniversalPlayerController(app);

  initTvModeControls();
  const searchCtrl = initTopbarSearch();

  document.getElementById('brand-btn')!.addEventListener('click', () => {
    state.searchQuery = '';
    (document.getElementById('global-search') as HTMLInputElement).value = '';
    document.getElementById('search-box')?.classList.remove('search-open');
    document.getElementById('search-toggle')?.classList.remove('has-query');
    void navigateTo('home');
  });
  document.getElementById('scan-status-pill')!.addEventListener('click', () => void navigateTo('sources'));
  document.getElementById('cover-status-pill')!.addEventListener('click', () => void navigateTo('sources'));
  document.getElementById('profile-pill')!.addEventListener('click', () => openAccountModal(getAccountCallbacks()));
  document.getElementById('kids-timer-pill')!.addEventListener('click', () => {
    if (state.kidsStatus) openParentalLockModal(state.kidsStatus, getAccountCallbacks());
  });

  document.getElementById('detail-backdrop')!.addEventListener('click', (e) => {
    if (e.target === e.currentTarget) closeDetail();
  });
  document.getElementById('account-backdrop')!.addEventListener('click', (e) => {
    if (e.target === e.currentTarget) document.getElementById('account-backdrop')!.classList.add('hidden');
  });
  document.getElementById('lb-close')!.addEventListener('click', closeLightbox);
  document.getElementById('lb-prev')!.addEventListener('click', () => stepLightbox(-1));
  document.getElementById('lb-next')!.addEventListener('click', () => stepLightbox(1));

  initSmartTopbar();
  player.onAudioStateChange((st) => syncOpenArtistPlayingRow(st));
  initSpatialNavigation(() => handleSpatialBackNavigation(searchCtrl));
  renderNavTabs();
}

function revealTopbar(): void {
  document.querySelector('.topbar')?.classList.remove('topbar-hidden');
}

function initSmartTopbar(): void {
  let lastY = window.scrollY || 0;
  let upAccum = 0;
  let upStartMs = 0;
  let rafId = 0;

  const isTopbarPinned = (): boolean => {
    if (document.getElementById('search-box')?.classList.contains('search-open')) return true;
    const topbar = document.querySelector('.topbar');
    if (topbar && document.activeElement && topbar.contains(document.activeElement)) return true;
    if (
      document.body.classList.contains('video-open') ||
      document.body.classList.contains('reader-open') ||
      document.body.classList.contains('music-np-open')
    ) {
      return false;
    }
    return false;
  };

  const evaluate = () => {
    rafId = 0;
    const topbar = document.querySelector('.topbar');
    if (!topbar) return;
    const y = Math.max(0, window.scrollY || 0);
    const dy = y - lastY;
    lastY = y;

    if (y <= 72 || isTopbarPinned()) {
      upAccum = 0;
      upStartMs = 0;
      topbar.classList.remove('topbar-hidden');
      return;
    }

    if (dy > 4) {
      // Scrolling downward -> hide header after clearing the top region
      upAccum = 0;
      upStartMs = 0;
      if (y > 118) {
        topbar.classList.add('topbar-hidden');
      }
    } else if (dy < -1) {
      // Scrolling back upward -> reveal smoothly after brief upward scroll
      const now = Date.now();
      if (upAccum === 0) upStartMs = now;
      upAccum += -dy;
      if (upAccum >= 44 || (upAccum >= 16 && now - upStartMs >= 130)) {
        topbar.classList.remove('topbar-hidden');
      }
    }
  };

  window.addEventListener(
    'scroll',
    () => {
      if (!rafId) rafId = requestAnimationFrame(evaluate);
    },
    { passive: true },
  );

  // Desktop convenience: hovering near very top edge also reveals the bar
  window.addEventListener(
    'mousemove',
    (e) => {
      if (e.clientY <= 24 && window.scrollY > 118) {
        revealTopbar();
      }
    },
    { passive: true },
  );
}

function syncOpenArtistPlayingRow(st: {
  active: boolean;
  playing: boolean;
  fileId: string | null;
}): void {
  const panel = document.getElementById('detail-panel');
  if (!panel) return;
  panel.querySelectorAll<HTMLElement>('.track-row[data-track-file-id]').forEach((row) => {
    const isThis = st.active && st.fileId === row.dataset.trackFileId;
    row.classList.toggle('is-playing', isThis);
    row.classList.toggle('is-paused', isThis && !st.playing);
    const btn = row.querySelector<HTMLButtonElement>('[data-play-track-idx]');
    if (btn) {
      btn.textContent = isThis ? (st.playing ? '♫ Läuft' : '▶ Weiter') : '▶ Abspielen';
      btn.classList.toggle('active', isThis);
    }
  });
}

async function loadProfilesState(): Promise<void> {
  try {
    const [profiles, pinState] = await Promise.all([
      api.listProfiles(),
      api.getParentalPinState(),
    ]);
    state.profiles = profiles;
    state.pinState = pinState;
    const currentId = getActiveProfileId();
    const active = profiles.find((p) => p.id === currentId) ?? profiles[0];
    if (active && active.id !== currentId) {
      setActiveProfileId(active.id);
    }
    renderProfilePill();
    renderNavTabs();
    await refreshKidsTimerPill();
  } catch {
    // ignore transient error during boot
  }
}

function renderProfilePill(): void {
  const pill = document.getElementById('profile-pill');
  const active = getActiveProfile();
  if (!pill || !active) return;
  const col = safeCssColor(active.avatar_color);
  pill.style.borderColor = col;
  pill.innerHTML = `
    <span class="profile-avatar-sm" style="background:${col}">${esc(active.avatar_key)}</span>
    <span class="profile-pill-name">${esc(active.name)}</span>
    <span style="opacity:0.65;font-size:0.68rem">▼</span>
  `;
}

async function refreshKidsTimerPill(): Promise<void> {
  const pill = document.getElementById('kids-timer-pill');
  const active = getActiveProfile();
  if (!pill) return;
  if (!active?.is_kids) {
    state.kidsStatus = null;
    pill.classList.add('hidden');
    return;
  }
  try {
    const st = await api.getParentalStatus(active.id);
    state.kidsStatus = st;
    if (st.is_bedtime_blocked) {
      pill.textContent = '🌙 Schlafenszeit';
      pill.classList.remove('hidden');
    } else if (st.remaining_seconds != null) {
      const remMin = Math.ceil(st.remaining_seconds / 60);
      pill.textContent = remMin > 0 ? `⏱ ${remMin} Min` : '⏱ Zeit abgelaufen';
      pill.classList.remove('hidden');
    } else {
      pill.textContent = '🧒 Kids-Modus';
      pill.classList.remove('hidden');
    }
  } catch {
    pill.classList.add('hidden');
  }
}

function getVisibleTabs(): { key: TabKey; label: string }[] {
  const active = getActiveProfile();
  if (!active?.is_kids) return TABS;
  const allowedKinds = new Set(active.kids_settings?.allowed_kinds ?? []);
  return TABS.filter(
    (t) => t.key === 'home' || t.key === 'playlists' || allowedKinds.has(t.key),
  );
}

function renderNavTabs(): void {
  const nav = document.getElementById('nav-tabs')!;
  const visible = getVisibleTabs();
  if (!visible.some((t) => t.key === state.tab)) {
    state.tab = 'home';
  }
  nav.innerHTML = visible
    .map(
      (t) =>
        `<button class="nav-tab ${state.tab === t.key ? 'active' : ''}" data-tab="${t.key}" data-focusable>${t.label}</button>`,
    )
    .join('');

  nav.querySelectorAll<HTMLButtonElement>('.nav-tab').forEach((btn) => {
    btn.addEventListener('click', () => {
      const key = btn.dataset.tab as TabKey;
      void navigateTo(key);
    });
  });
}

async function navigateTo(tab: TabKey): Promise<void> {
  state.tab = tab;
  revealTopbar();
  renderNavTabs();
  await refreshCurrentView();
  if ('scrollBehavior' in document.documentElement.style) window.scrollTo({ top: 0, behavior: 'smooth' });
  else window.scrollTo(0, 0);
}

const GENRE_TABS: ReadonlySet<TabKey> = new Set(['movie', 'series', 'anime', 'music']);
const FRANCHISE_TABS: ReadonlySet<TabKey> = new Set(['movie', 'series', 'anime']);

async function loadSourcesTab(): Promise<void> {
  disconnectGridObserver();
  const [sources, info, caps, stats, scanStatus, metaStatus] = await Promise.all([
    api.listSources(),
    api.getServerInfo(),
    api.getCapabilities(),
    api.getStats(),
    api.getScanStatus(),
    api.getMetadataStatus(),
  ]);
  state.sources = sources;
  state.serverInfo = info;
  state.capabilities = caps;
  state.stats = stats;
  state.scanStatus = scanStatus;
  state.artworkJob = metaStatus.job;
  state.artworkCoverage = metaStatus.coverage;
  await renderSourcesDashboard();
}

async function loadPlaylistsTab(): Promise<void> {
  disconnectGridObserver();
  const data = await api.listPlaylists();
  state.playlistsData = data;
  const main = document.getElementById('main-content')!;
  renderPlaylistsTab(main, data, getActiveProfile(), renderMediaCard, {
    onOpenMedia: (id) => void openMediaDetail(id),
    onSwitchProfile: async (pid) => {
      setActiveProfileId(pid);
      await loadProfilesState();
      await refreshCurrentView();
    },
    onReload: () => refreshCurrentView(),
    showToast,
  });
}

async function loadGroupedBooksTab(mode: 'series' | 'author'): Promise<void> {
  const res = await api.getGroupedBooks({
    mode,
    q: state.searchQuery || undefined,
    sort: state.sortMode === 'default' ? undefined : state.sortMode,
    min_rating: state.minRating > 0 ? state.minRating : undefined,
    favorite_only: state.favoriteOnly || undefined,
    include_offline: !state.hideOffline,
    limit: 50000,
    offset: 0,
  });
  state.bookCatalog = res;
  state.bookCatalogEntries = res.entries;
  renderGroupedBooksView();
}

function mapMusicAlbumSortMode(sortMode: string): string {
  switch (sortMode) {
    case 'title_desc':
      return 'album_desc';
    case 'year_desc':
      return 'year_desc';
    case 'episodes_desc':
      return 'tracks_desc';
    case 'genre_asc':
      return 'artist_asc';
    default:
      return 'album_asc';
  }
}

async function loadMusicAlbumsTab(): Promise<void> {
  const activeGenre = state.selectedGenreByTab['music'] || undefined;
  const [albums, genres] = await Promise.all([
    api.listMusicAlbums({
      q: state.searchQuery || undefined,
      genre: activeGenre,
      sort: mapMusicAlbumSortMode(state.sortMode),
    }),
    api.listGenres('music').catch(() => [] as GenreCount[]),
  ]);
  state.musicAlbums = albums;
  state.genresByKind['music'] = genres;
  renderMusicAlbumsView();
}

async function loadCatalogTab(): Promise<void> {
  const supportsGenres = GENRE_TABS.has(state.tab);
  const activeGenre = supportsGenres ? state.selectedGenreByTab[state.tab] || undefined : undefined;
  const isFranchiseTab = state.searchQuery.length === 0 && FRANCHISE_TABS.has(state.tab);
  const [items, franchises, genres] = await Promise.all([
    api.queryMedia({
      kind: state.tab === 'home' || state.tab === 'playlists' ? undefined : state.tab,
      q: state.searchQuery || undefined,
      genre: activeGenre,
      min_rating: state.minRating > 0 ? state.minRating : undefined,
      favorite_only: state.favoriteOnly || undefined,
      include_offline: !state.hideOffline,
      sort: state.sortMode === 'default' ? undefined : state.sortMode,
      limit: 50000,
    }),
    isFranchiseTab && state.groupFranchises
      ? api.listFranchises(state.tab)
      : Promise.resolve([] as FranchiseSummary[]),
    supportsGenres
      ? api.listGenres(state.tab).catch(() => [] as GenreCount[])
      : Promise.resolve([] as GenreCount[]),
  ]);
  state.catalogItems = items;
  state.franchises = franchises;
  if (supportsGenres) state.genresByKind[state.tab] = genres;
  renderCatalogView();
}

async function refreshCurrentView(): Promise<void> {
  try {
    if (state.tab === 'sources') return await loadSourcesTab();
    if (state.tab === 'playlists' && state.searchQuery.length === 0) return await loadPlaylistsTab();
    if (state.tab === 'book' && state.bookGroupMode !== 'none') {
      return await loadGroupedBooksTab(state.bookGroupMode);
    }
    if (state.tab === 'music' && state.musicViewMode === 'albums') return await loadMusicAlbumsTab();
    if (state.searchQuery.length > 0 || state.tab !== 'home') return await loadCatalogTab();

    disconnectGridObserver();
    const [home, stats] = await Promise.all([api.getHome(), api.getStats()]);
    state.home = home;
    state.stats = stats;
    renderHomeView();
  } catch (err) {
    const main = document.getElementById('main-content')!;
    main.innerHTML = `<div class="empty-state"><h2>Verbindung zum LHMC Media-Core fehlgeschlagen</h2><p style="margin-top:8px">${esc((err as Error).message)}</p></div>`;
  }
}

async function pollLiveScanStatus(): Promise<void> {
  try {
    const [active, metaStatus] = await Promise.all([
      api.getScanStatus(),
      api.getMetadataStatus().catch(() => null),
    ]);
    state.scanStatus = active;
    const pill = document.getElementById('scan-status-pill')!;
    if (active.length > 0) {
      const totalFiles = active.reduce((acc, s) => acc + s.files_total, 0);
      const doneFiles = active.reduce((acc, s) => acc + s.files_processed, 0);
      const pct = totalFiles > 0 ? Math.min(99, Math.round((doneFiles / totalFiles) * 100)) : 0;
      const summaryTxt = totalFiles > 0 ? `Scan ${pct}%` : 'Scan...';
      const detailTip = active
        .map((s) => `${s.source_name}: ${s.files_processed.toLocaleString('de-DE')} / ${s.files_total.toLocaleString('de-DE')}`)
        .join(' | ');
      pill.innerHTML = `<span class="scan-pulse"></span><span>${esc(summaryTxt)}</span>`;
      pill.title = detailTip;
      pill.classList.remove('hidden');
    } else {
      pill.classList.add('hidden');
    }

    const coverPill = document.getElementById('cover-status-pill')!;
    if (metaStatus) {
      state.artworkJob = metaStatus.job;
      state.artworkCoverage = metaStatus.coverage;
      if (metaStatus.job.running) {
        const pct =
          metaStatus.job.total > 0
            ? Math.min(99, Math.round((metaStatus.job.processed / metaStatus.job.total) * 100))
            : 0;
        coverPill.innerHTML = `<span>🎨 ${pct}%</span>`;
        coverPill.title = `Cover-Arts: ${metaStatus.job.processed}/${metaStatus.job.total} · ${metaStatus.job.current_title ?? ''}`;
        coverPill.classList.remove('hidden');
      } else {
        coverPill.classList.add('hidden');
      }
    }

    if (state.tab === 'sources' && (active.length > 0 || metaStatus?.job.running)) {
      state.stats = await api.getStats();
      await renderSourcesDashboard();
    }
  } catch {
    // ignore transient poll errors
  }
}

// ============================================================================
// HOME VIEW (HERO + NETFLIX CAROUSELS)
// ============================================================================
function pickHomeHeroCandidate(home: HomeShelves): MediaItemSummary | null {
  const isCleanFeature = (m: MediaItemSummary) =>
    !/\b(extra|extras|bonus|commentary|trailer|sample|ncop|nced)\b/i.test(m.title);

  const primaryLists = [home.movies, home.series, home.anime];
  if (home.continue_watching[0]?.media) return home.continue_watching[0].media;
  if (home.top_rated[0]) return home.top_rated[0];

  for (const list of primaryLists) {
    const match = list.find((m) => isCleanFeature(m) && !!m.backdrop_path);
    if (match) return match;
  }
  for (const list of primaryLists) {
    const match = list.find(isCleanFeature);
    if (match) return match;
  }
  return home.movies[0] ?? home.recently_added[0] ?? null;
}

function renderLinkedWatchlistShelf(lwl: HomeShelves['linked_watchlists'][number]): string {
  return `
    <section class="shelf">
      <div class="shelf-header">
        <h2 class="shelf-title">
          <span class="profile-avatar-sm" style="background:${safeCssColor(lwl.avatar_color)}">${esc(lwl.avatar_key)}</span>
          Watchlist: ${esc(lwl.profile_name)}
          <span class="badge badge-duo">👥 Gemeinsame Liste</span>
          <span class="shelf-count">${lwl.items.length}</span>
        </h2>
        <div class="shelf-controls">
          <button class="pill-btn" data-switch-duo-id="${esc(lwl.profile_id)}" data-focusable>Zu ${esc(lwl.profile_name)} wechseln</button>
          <button class="scroll-arrow" data-scroll-dir="-1" aria-label="Links scrollen">‹</button>
          <button class="scroll-arrow" data-scroll-dir="1" aria-label="Rechts scrollen">›</button>
        </div>
      </div>
      <div class="carousel">${lwl.items.map((item) => renderMediaCard(item, 'poster')).join('')}</div>
    </section>
  `;
}

function buildHomeShelves(home: HomeShelves): string[] {
  const shelves: string[] = [];

  if (home.continue_watching.length > 0) {
    shelves.push(renderContinueWatchingShelf(home.continue_watching));
  }
  if (home.my_watchlist.length > 0) {
    shelves.push(
      renderMediaShelf(
        `★ Meine Watchlist (${home.active_profile.name})`,
        home.my_watchlist,
        'playlists',
        'poster',
        undefined,
        'watchlist',
      ),
    );
  }
  for (const lwl of home.linked_watchlists) {
    if (lwl.items.length > 0) shelves.push(renderLinkedWatchlistShelf(lwl));
  }
  if (home.franchises.length > 0) {
    shelves.push(`
      <section class="shelf">
        <div class="shelf-header">
          <h2 class="shelf-title">📚 Reihen & Franchises <span class="shelf-count">${home.franchises.length}</span></h2>
          <div class="shelf-controls">
            <button class="pill-btn" data-open-tab="movie" data-focusable>Alle Filme & Reihen →</button>
            <button class="scroll-arrow" data-scroll-dir="-1" aria-label="Links scrollen">‹</button>
            <button class="scroll-arrow" data-scroll-dir="1" aria-label="Rechts scrollen">›</button>
          </div>
        </div>
        <div class="carousel">${home.franchises.slice(0, 28).map((fr) => renderFranchiseCard(fr)).join('')}</div>
      </section>
    `);
  }

  const standardShelves: Array<{
    title: string;
    items: MediaItemSummary[];
    key: string;
    shape: 'poster' | 'square' | 'photo';
    statKind?: string;
  }> = [
    { title: 'Deine Top-Bewertungen', items: home.top_rated, key: 'top_rated', shape: 'poster' },
    { title: 'Zuletzt hinzugefügt', items: home.recently_added, key: 'recent', shape: 'poster' },
    { title: 'Filme', items: home.movies, key: 'movie', shape: 'poster', statKind: 'movie' },
    { title: 'Serien', items: home.series, key: 'series', shape: 'poster', statKind: 'series' },
    { title: 'Anime', items: home.anime, key: 'anime', shape: 'poster', statKind: 'anime' },
    { title: 'Fotos & RAW-Alben', items: home.photos, key: 'photo', shape: 'photo', statKind: 'photo' },
    { title: 'Videos · Kamera-Aufnahmen', items: home.home_videos, key: 'home_video', shape: 'photo', statKind: 'home_video' },
    { title: 'Audio · Extrahiert & Aufnahmen', items: home.audio_recordings, key: 'audio', shape: 'square', statKind: 'audio' },
    { title: 'Musik', items: home.music, key: 'music', shape: 'square', statKind: 'music' },
    { title: 'Musikvideos', items: home.music_videos, key: 'music_video', shape: 'photo', statKind: 'music_video' },
    { title: 'Bücher (.epub)', items: home.books, key: 'book', shape: 'poster', statKind: 'book' },
    { title: 'Hörbücher', items: home.audiobooks, key: 'audiobook', shape: 'square', statKind: 'audiobook' },
  ];

  for (const s of standardShelves) {
    if (s.items.length > 0) {
      const total = s.statKind ? state.stats?.by_kind[s.statKind] : undefined;
      shelves.push(renderMediaShelf(s.title, s.items, s.key, s.shape, total));
    }
  }
  return shelves;
}

function renderHomeView(): void {
  const main = document.getElementById('main-content')!;
  const home = state.home;
  if (!home) return;

  const heroCandidate = pickHomeHeroCandidate(home);
  const heroHtml = heroCandidate ? renderHeroBanner(heroCandidate) : renderWelcomeHero();
  const shelves = buildHomeShelves(home);

  const emptyMsg = home.active_profile.is_kids
    ? '<div class="empty-state"><h3>🧒 Noch keine Inhalte für dieses Kinder-Konto freigegeben</h3><p style="margin-top:8px">Eltern können in einem Erwachsenen-Profil beliebige Filme, Serien oder ganze Reihen (z. B. Asterix, Ice Age, Harry Potter) mit einem Klick freigeben.</p></div>'
    : '<div class="empty-state">Noch keine Medien indexiert — Laufwerke unter <b>⚙ Server</b> prüfen oder Scan abwarten.</div>';

  main.innerHTML = `${heroHtml}<div class="shelves-wrap">${shelves.join('') || emptyMsg}</div>`;

  bindImageFallbacks(main);
  wireCardEvents(main);
  wireHeroEvents(main, heroCandidate);
  wireShelfScrollArrows(main);
  focusFirstInActiveView('#hero-play, .media-card');
  main.querySelectorAll<HTMLButtonElement>('[data-switch-duo-id]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      setActiveProfileId(btn.dataset.switchDuoId!);
      await loadProfilesState();
      await refreshCurrentView();
      showToast('Zum gemeinsamen Duo-Account gewechselt');
    });
  });
}

function renderWelcomeHero(): string {
  return `
    <section class="hero">
      <div class="hero-scrim"></div>
      <div class="hero-inner">
        <img src="/logo-full.png" alt="LHMC – Local Host Media Centre" style="height:108px;width:auto;object-fit:contain;align-self:flex-start;margin-bottom:4px" />
        <div class="hero-kicker">LHMC · 100% LOCAL-FIRST MEDIA CENTRE</div>
        <h1 class="hero-title">Dein privates Heimkino.<br/>Null Cloud. Alle Geräte.</h1>
        <p class="hero-overview">
          Filme, Serien, Anime, Musik, Musikvideos, EPUB-Bücher, Hörbücher und Canon-R5-RAW-Alben —
          direkt von deinen lokalen Festplatten auf PC, Smartphone und LG Smart-TV gestreamt.
        </p>
        <div class="hero-actions">
          <button id="hero-open-sources" class="btn-primary" data-focusable>⚙ Laufwerke & Scan öffnen</button>
        </div>
      </div>
    </section>
  `;
}

function renderHeroBanner(item: MediaItemSummary): string {
  const scoreBadge = item.rating?.score_10
    ? `<span class="badge badge-gold">★ ${item.rating.score_10.toFixed(1)} / 10</span>`
    : '';
  const masterBadge = item.rating?.is_masterpiece
    ? `<span class="badge badge-gold">👑 Meisterwerk</span>`
    : '';
  const metaBits = [
    `<span class="badge badge-kind">${KIND_LABELS[item.kind]}</span>`,
    item.release_year ? `<span>${item.release_year}</span>` : '',
    item.artist_or_author ? `<span>${esc(item.artist_or_author)}</span>` : '',
    item.collection_name ? `<span>${esc(item.collection_name)}</span>` : '',
    ...item.genres.slice(0, 3).map((g) => `<span class="badge">${esc(g)}</span>`),
    scoreBadge,
    masterBadge,
  ]
    .filter(Boolean)
    .join('');

  const hasHdBg = Boolean(item.backdrop_path);
  const titleHeading = item.logo_path
    ? `<img class="hero-logo" src="${artworkUrl(item.id, 'logo', item.updated_at)}" decoding="async" alt="${esc(item.title)}" data-img-fallback="hero-title" data-hero-title="${esc(item.title)}" />`
    : `<h1 class="hero-title">${esc(item.title)}</h1>`;

  return `
    <section class="hero">
      <img class="hero-bg ${hasHdBg ? 'hd-backdrop' : ''}" src="${artworkUrl(item.id, 'backdrop', item.updated_at, 1600)}" decoding="async" alt="" data-img-fallback="hide" />
      <div class="hero-scrim"></div>
      <div class="hero-inner">
        <div class="hero-kicker">LHMC HIGHLIGHT · ${KIND_LABELS[item.kind].toUpperCase()}</div>
        ${titleHeading}
        <div class="hero-meta">${metaBits}</div>
        ${item.overview ? `<p class="hero-overview">${esc(item.overview)}</p>` : ''}
        <div class="hero-actions">
          <button id="hero-play" class="btn-primary" data-focusable>▶ Jetzt öffnen / Abspielen</button>
          <button id="hero-detail" class="btn-secondary" data-focusable>ℹ Details & Bewerten</button>
        </div>
      </div>
    </section>
  `;
}

function wireHeroEvents(container: HTMLElement, heroItem: MediaItemSummary | null): void {
  container.querySelector('#hero-open-sources')?.addEventListener('click', () => void navigateTo('sources'));
  if (!heroItem) return;
  container.querySelector('#hero-detail')?.addEventListener('click', () => void openMediaDetail(heroItem.id));
  container.querySelector('#hero-play')?.addEventListener('click', async () => {
    if (heroItem.primary_file_id && (heroItem.kind === 'movie' || heroItem.kind === 'music_video')) {
      await player.playVideo({
        fileId: heroItem.primary_file_id,
        title: heroItem.title,
        isKidsProfile: Boolean(getActiveProfile()?.is_kids),
        onProgressSaved: () => void refreshCurrentView(),
        onParentalBlocked: (st) => openParentalLockModal(st, getAccountCallbacks()),
        onWatchTimerUpdated: () => void refreshKidsTimerPill(),
      });
    } else {
      await openMediaDetail(heroItem.id);
    }
  });
}

function renderContinueWatchingShelf(items: ContinueWatchingItem[]): string {
  const cards = items
    .map((cw) => {
      const pct =
        cw.progress.progress_percent ??
        (cw.progress.duration_ms > 0
          ? Math.min(100, (cw.progress.position_ms / cw.progress.duration_ms) * 100)
          : 15);
      const epTag =
        cw.season_number != null && cw.episode_number != null
          ? `S${String(cw.season_number).padStart(2, '0')}E${String(cw.episode_number).padStart(2, '0')}`
          : cw.progress.locator
            ? `${Math.round(pct)} % gelesen`
            : formatDuration(cw.progress.position_ms);

      return `
        <div class="card-action-wrap wide">
          <button class="media-card wide" data-media-id="${esc(cw.media.id)}" data-focusable>
            <div class="card-poster">
              <div class="poster-fallback" style="--hue-a:${hashHue(cw.media.title)}">
                <span class="poster-fallback-kind">${KIND_LABELS[cw.media.kind]}</span>
                <span class="poster-fallback-title">${esc(cw.media.title)}</span>
              </div>
              <img src="${artworkUrl(cw.media.id, 'poster', cw.media.updated_at, 360)}" loading="lazy" decoding="async" alt="${esc(cw.media.title)}" data-img-fallback="remove" />
              <div class="card-badges">
                <span class="badge badge-kind">${esc(epTag)}</span>
                ${!cw.media.has_online_files ? '<span class="badge badge-offline">Offline</span>' : ''}
              </div>
              <div class="progress-track"><div class="progress-fill" style="width:${pct.toFixed(1)}%"></div></div>
            </div>
            <div class="card-body">
              <div class="card-title">${esc(cw.media.title)}</div>
              <div class="card-sub">${esc(cw.episode_title || cw.media.artist_or_author || `${Math.round(pct)} %`)}</div>
            </div>
          </button>
          <button class="card-remove-btn" data-remove-cw="${esc(cw.media.id)}" data-focusable title="Aus Weiterschauen entfernen" aria-label="Aus Weiterschauen entfernen">✕</button>
        </div>
      `;
    })
    .join('');

  return `
    <section class="shelf">
      <div class="shelf-header">
        <h2 class="shelf-title">Weiterschauen <span class="shelf-count">${items.length}</span></h2>
        <div class="shelf-controls">
          <button class="scroll-arrow" data-scroll-dir="-1" aria-label="Links scrollen">‹</button>
          <button class="scroll-arrow" data-scroll-dir="1" aria-label="Rechts scrollen">›</button>
        </div>
      </div>
      <div class="carousel">${cards}</div>
    </section>
  `;
}

function renderMediaShelf(
  title: string,
  items: MediaItemSummary[],
  shelfKey: string,
  shape: 'poster' | 'square' | 'photo',
  totalCount?: number,
  removeAction?: 'watchlist',
): string {
  const countLabel = totalCount != null ? totalCount.toLocaleString('de-DE') : String(items.length);
  const canOpenAll = TABS.some((t) => t.key === shelfKey);
  const cardsHtml = items
    .map((item) => {
      const card = renderMediaCard(item, shape);
      if (removeAction === 'watchlist') {
        return `<div class="card-action-wrap">${card}<button class="card-remove-btn" data-remove-wl="${esc(item.id)}" data-focusable title="Von Watchlist entfernen" aria-label="Von Watchlist entfernen">✕</button></div>`;
      }
      return card;
    })
    .join('');
  return `
    <section class="shelf">
      <div class="shelf-header">
        <h2 class="shelf-title">${esc(title)} <span class="shelf-count">${countLabel}</span></h2>
        <div class="shelf-controls">
          ${canOpenAll ? `<button class="pill-btn" data-open-tab="${shelfKey}" data-focusable>Alle ansehen →</button>` : ''}
          <button class="scroll-arrow" data-scroll-dir="-1" aria-label="Links scrollen">‹</button>
          <button class="scroll-arrow" data-scroll-dir="1" aria-label="Rechts scrollen">›</button>
        </div>
      </div>
      <div class="carousel">${cardsHtml}</div>
    </section>
  `;
}

function formatMediaCardScoreBadge(item: MediaItemSummary): string {
  if (item.rating?.score_10) {
    return `<span class="badge badge-gold">★ ${item.rating.score_10.toFixed(1)}</span>`;
  }
  return item.rating?.is_favorite ? '<span class="badge badge-gold">♥</span>' : '';
}

function formatMediaCardStatusBadge(item: MediaItemSummary): string {
  if (!item.has_online_files) return '<span class="badge badge-offline">Offline</span>';
  if (item.in_my_watchlist) return '<span class="badge badge-watchlist">★ Liste</span>';
  return item.folder_watched_hint ? '<span class="badge">✓</span>' : '';
}

function formatMediaCardSubtitle(item: MediaItemSummary): string {
  const colPrefix = item.collection_name ? `${item.collection_name} · ` : '';
  if (item.kind === 'photo') return `${colPrefix}${item.file_count} Fotos`;
  if (item.kind === 'home_video') {
    return `${colPrefix}${item.file_count} ${item.file_count === 1 ? 'Video' : 'Videos'}`;
  }
  if (item.kind === 'audio') {
    return `${colPrefix}${item.file_count} ${item.file_count === 1 ? 'Aufnahme' : 'Aufnahmen'}`;
  }
  const yearSuffix = item.release_year ? ` · ${item.release_year}` : '';
  if (item.kind === 'series' || item.kind === 'anime') {
    const countPart = item.episode_count > 0 ? `${item.episode_count} Episoden` : `${item.file_count} Dateien`;
    return `${countPart}${yearSuffix}`;
  }
  if (item.artist_or_author) return `${item.artist_or_author}${yearSuffix}`;
  return [item.release_year, item.genres[0], item.collection_name].filter(Boolean).join(' · ') || KIND_LABELS[item.kind];
}

function renderMediaCard(item: MediaItemSummary, shape: 'poster' | 'square' | 'photo'): string {
  const extraClass = shape === 'photo' ? 'photo-card' : shape === 'square' ? 'square-card' : '';
  const pct =
    item.latest_progress && !item.latest_progress.completed && item.latest_progress.duration_ms > 0
      ? Math.min(100, (item.latest_progress.position_ms / item.latest_progress.duration_ms) * 100)
      : 0;

  return `
    <button class="media-card ${extraClass}" data-media-id="${esc(item.id)}" data-focusable>
      <div class="card-poster">
        <div class="poster-fallback" style="--hue-a:${hashHue(item.title)}">
          <span class="poster-fallback-kind">${KIND_LABELS[item.kind]}</span>
          <span class="poster-fallback-title">${esc(item.title)}</span>
        </div>
        <img src="${artworkUrl(item.id, 'poster', item.updated_at, 360)}" loading="lazy" decoding="async" alt="${esc(item.title)}" data-img-fallback="remove" />
        <div class="card-badges">
          <div>${formatMediaCardStatusBadge(item)}</div>
          <div>${formatMediaCardScoreBadge(item)}</div>
        </div>
        ${renderLinkedWatchlistBadges(item.linked_group_watchlists)}
        ${pct > 0 ? `<div class="progress-track"><div class="progress-fill" style="width:${pct.toFixed(1)}%"></div></div>` : ''}
      </div>
      <div class="card-body">
        <div class="card-title">${esc(item.title)}</div>
        <div class="card-sub">${esc(formatMediaCardSubtitle(item))}</div>
      </div>
    </button>
  `;
}

function renderLinkedWatchlistBadges(
  badges: Array<{ avatar_color: string; profile_name: string }> | undefined,
): string {
  if (!badges || badges.length === 0) return '';
  return `<div class="card-bottom-badges">${badges
    .slice(0, 2)
    .map(
      (b) =>
        `<span class="badge badge-duo" style="background:${safeCssColor(b.avatar_color)}e6">👥 ${esc(b.profile_name)}</span>`,
    )
    .join('')}</div>`;
}

function renderRatingFilterSelect(): string {
  return `
    <select id="flt-rating" class="filter-select" data-focusable aria-label="Mindestbewertung">
      <option value="0" ${state.minRating === 0 ? 'selected' : ''}>Alle Bewertungen</option>
      <option value="7" ${state.minRating === 7 ? 'selected' : ''}>★ Ab 7.0</option>
      <option value="8" ${state.minRating === 8 ? 'selected' : ''}>★ Ab 8.0</option>
      <option value="9" ${state.minRating === 9 ? 'selected' : ''}>★ Ab 9.0</option>
    </select>
    <button id="flt-fav" class="pill-btn ${state.favoriteOnly ? 'active' : ''}" data-focusable>♥ Nur Favoriten</button>
  `;
}

async function triggerMusicTagIndexing(): Promise<void> {
  try {
    const res = await api.triggerMusicTagIndex();
    showToast(
      res.started
        ? '🏷 ID3/FLAC-Tags werden im Hintergrund eingelesen...'
        : '🏷 Tag-Scan läuft bereits...',
    );
    window.setTimeout(() => void refreshCurrentView(), 3500);
  } catch {
    showToast('Tag-Scan konnte nicht gestartet werden');
  }
}

function wireCatalogFilterControls(main: HTMLElement, genreTabKey: TabKey, resetScroll: boolean): void {
  const applyRefresh = () => {
    if (resetScroll) {
      window.scrollTo(0, 0);
      revealTopbar();
    }
    void refreshCurrentView();
  };

  main.querySelectorAll<HTMLButtonElement>('[data-music-mode]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.musicViewMode = btn.dataset.musicMode === 'albums' ? 'albums' : 'artists';
      void refreshCurrentView();
    });
  });

  main.querySelectorAll<HTMLButtonElement>('[data-book-mode]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.bookGroupMode = (btn.dataset.bookMode as 'series' | 'author' | 'none') || 'series';
      applyRefresh();
    });
  });

  document.getElementById('flt-genre')?.addEventListener('change', (e) => {
    state.selectedGenreByTab[genreTabKey] = (e.target as HTMLSelectElement).value || '';
    applyRefresh();
  });

  document.getElementById('flt-index-tags')?.addEventListener('click', () => void triggerMusicTagIndexing());
  document.getElementById('empty-index-tags')?.addEventListener('click', () => void triggerMusicTagIndexing());

  document.getElementById('flt-group')?.addEventListener('click', () => {
    state.groupFranchises = !state.groupFranchises;
    applyRefresh();
  });

  document.getElementById('flt-sort')?.addEventListener('change', (e) => {
    state.sortMode = (e.target as HTMLSelectElement).value || 'default';
    applyRefresh();
  });

  document.getElementById('flt-rating')?.addEventListener('change', (e) => {
    state.minRating = Number((e.target as HTMLSelectElement).value) || 0;
    applyRefresh();
  });

  document.getElementById('flt-fav')?.addEventListener('click', () => {
    state.favoriteOnly = !state.favoriteOnly;
    applyRefresh();
  });

  document.getElementById('flt-online')?.addEventListener('click', () => {
    state.hideOffline = !state.hideOffline;
    applyRefresh();
  });
}

function renderFranchiseCard(fr: FranchiseSummary): string {
  const yearLabel =
    fr.year_start && fr.year_end && fr.year_start !== fr.year_end
      ? `${fr.year_start}–${fr.year_end}`
      : fr.year_start
        ? String(fr.year_start)
        : '';
  const kindLabel =
    fr.kinds.length > 1
      ? fr.kinds.map((k) => KIND_LABELS[k] ?? k).join(' + ')
      : fr.total_episodes > 0
        ? `${fr.item_count} Teile · ${fr.total_episodes} Ep.`
        : `${fr.item_count} Filme`;
  const sub = [kindLabel, yearLabel].filter(Boolean).join(' · ');
  const score = fr.average_rating
    ? `<span class="badge badge-gold">★ ${fr.average_rating.toFixed(1)}</span>`
    : '';
  const duoBadgeHtml = renderLinkedWatchlistBadges(fr.linked_group_watchlists);

  return `
    <button class="media-card" data-franchise-key="${esc(fr.key)}" data-focusable>
      <div class="card-poster">
        <div class="poster-fallback" style="--hue-a:${hashHue(fr.title)}">
          <span class="poster-fallback-kind">Reihe · ${fr.item_count} Teile</span>
          <span class="poster-fallback-title">${esc(fr.title)}</span>
        </div>
        <img src="${artworkUrl(fr.poster_media_id, 'poster', fr.poster_updated_at, 360)}" loading="lazy" decoding="async" alt="${esc(fr.title)}" data-img-fallback="remove" />
        <div class="card-badges">
          <div><span class="badge badge-franchise">📚 ${fr.item_count} Teile</span></div>
          <div>${score}</div>
        </div>
        ${duoBadgeHtml}
      </div>
      <div class="card-body">
        <div class="card-title">${esc(fr.title)}</div>
        <div class="card-sub">${esc(sub)}</div>
      </div>
    </button>
  `;
}

function wireShelfScrollArrows(container: HTMLElement): void {
  container.querySelectorAll<HTMLButtonElement>('.scroll-arrow').forEach((btn) => {
    btn.addEventListener('click', () => {
      const shelf = btn.closest('.shelf');
      const car = shelf?.querySelector('.carousel');
      if (car) {
        const dir = Number(btn.dataset.scrollDir || 1);
        const dx = dir * Math.max(420, car.clientWidth * 0.72);
        if ('scrollBehavior' in document.documentElement.style) car.scrollBy({ left: dx, behavior: 'smooth' });
        else car.scrollLeft += dx;
      }
    });
  });

  container.querySelectorAll<HTMLButtonElement>('[data-open-tab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      void navigateTo(btn.dataset.openTab as TabKey);
    });
  });
}

function renderBookGroupCard(bg: BookGroupSummary): string {
  const isAuthor = bg.mode === 'author';
  const unit = isAuthor ? 'Bücher' : 'Bände';
  const badgeText = isAuthor
    ? `✍ ${bg.book_count.toLocaleString('de-DE')} ${unit}`
    : `📚 ${bg.book_count.toLocaleString('de-DE')} ${unit}`;
  const sub = isAuthor
    ? bg.sample_titles[0] || `${bg.book_count} Bücher`
    : bg.author_hint || bg.sample_titles[0] || `${bg.book_count} Bände`;
  const score = bg.average_rating
    ? `<span class="badge badge-gold">★ ${bg.average_rating.toFixed(1)}</span>`
    : '';
  const duoBadgeHtml = renderLinkedWatchlistBadges(bg.linked_group_watchlists);

  return `
    <button class="media-card" data-book-group-mode="${esc(bg.mode)}" data-book-group-key="${esc(bg.key)}" data-focusable>
      <div class="card-poster">
        <div class="poster-fallback" style="--hue-a:${hashHue(bg.title)}">
          <span class="poster-fallback-kind">${isAuthor ? 'Autor' : 'Buchreihe'} · ${bg.book_count} ${unit}</span>
          <span class="poster-fallback-title">${esc(bg.title)}</span>
        </div>
        <img src="${artworkUrl(bg.poster_media_id, 'poster', bg.poster_updated_at, 360)}" loading="lazy" decoding="async" alt="${esc(bg.title)}" data-img-fallback="remove" />
        <div class="card-badges">
          <div><span class="badge badge-franchise">${esc(badgeText)}</span></div>
          <div>${score}</div>
        </div>
        ${duoBadgeHtml}
      </div>
      <div class="card-body">
        <div class="card-title">${esc(bg.title)}</div>
        <div class="card-sub">${esc(sub)}</div>
      </div>
    </button>
  `;
}

function wireCardEvents(container: HTMLElement): void {
  container.querySelectorAll<HTMLButtonElement>('[data-remove-cw]').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      e.preventDefault();
      const id = btn.dataset.removeCw;
      if (!id) return;
      btn.disabled = true;
      try {
        await api.removeFromContinueWatching(id);
        showToast('Aus Weiterschauen entfernt');
        await refreshCurrentView();
      } catch (err) {
        btn.disabled = false;
        showToast(`Fehler: ${(err as Error).message}`);
      }
    });
  });
  container.querySelectorAll<HTMLButtonElement>('[data-remove-wl]').forEach((btn) => {
    btn.addEventListener('click', async (e) => {
      e.stopPropagation();
      e.preventDefault();
      const id = btn.dataset.removeWl;
      if (!id) return;
      btn.disabled = true;
      try {
        await api.toggleWatchlist(id);
        showToast('Von Watchlist entfernt');
        await refreshCurrentView();
      } catch (err) {
        btn.disabled = false;
        showToast(`Fehler: ${(err as Error).message}`);
      }
    });
  });
  container.querySelectorAll<HTMLElement>('[data-media-id]').forEach((el) => {
    el.addEventListener('click', () => {
      const id = el.dataset.mediaId;
      if (id) void openMediaDetail(id);
    });
  });
  container.querySelectorAll<HTMLElement>('[data-franchise-key]').forEach((el) => {
    el.addEventListener('click', () => {
      const key = el.dataset.franchiseKey;
      if (key) {
        state.openDetail = null;
        state.openFranchiseKey = key;
        void openFranchiseModal(key, getFranchiseCallbacks());
      }
    });
  });
  container.querySelectorAll<HTMLElement>('[data-book-group-key]').forEach((el) => {
    el.addEventListener('click', () => {
      const key = el.dataset.bookGroupKey;
      const mode = el.dataset.bookGroupMode || 'series';
      if (key) {
        state.openDetail = null;
        state.openFranchiseKey = `book-${mode}:${key}`;
        void openBookGroupModal(mode, key, getFranchiseCallbacks());
      }
    });
  });
  container.querySelectorAll<HTMLElement>('[data-music-album]').forEach((el) => {
    el.addEventListener('click', () => {
      const mid = el.dataset.albumMediaId;
      const albumName = el.dataset.musicAlbum || null;
      if (mid) {
        state.artistTrackSort = 'album';
        state.artistTrackGenre = '';
        state.artistFocusAlbum = albumName;
        void openMediaDetail(mid);
      }
    });
  });
}

function renderMusicAlbumCard(alb: MusicAlbumSummary): string {
  const coverSrc = alb.cover_file_id
    ? previewUrl(alb.cover_file_id, 360)
    : artworkUrl(alb.media_item_id, 'poster', alb.updated_at, 360);
  const subParts = [alb.artist, alb.year ? String(alb.year) : '', alb.genres[0] || ''].filter(Boolean);
  return `
    <button class="media-card square-card" data-music-album="${esc(alb.album)}" data-album-media-id="${esc(alb.media_item_id)}" data-focusable>
      <div class="card-poster">
        <div class="poster-fallback" style="--hue-a:${hashHue(alb.album)}">
          <span class="poster-fallback-kind">Album · ${alb.track_count} Titel</span>
          <span class="poster-fallback-title">${esc(alb.album)}</span>
        </div>
        <img src="${coverSrc}" loading="lazy" decoding="async" alt="${esc(alb.album)}" data-img-fallback="remove" />
        <div class="card-badges">
          <div><span class="badge">💿 ${alb.track_count}</span></div>
          <div>${alb.year ? `<span class="badge">${alb.year}</span>` : ''}</div>
        </div>
      </div>
      <div class="card-body">
        <div class="card-title">${esc(alb.album)}</div>
        <div class="card-sub">${esc(subParts.join(' · ') || `${alb.track_count} Titel`)}</div>
      </div>
    </button>
  `;
}

function renderMusicAlbumsView(): void {
  disconnectGridObserver();
  const main = document.getElementById('main-content')!;
  const genres = state.genresByKind['music'] ?? [];
  const activeGenre = state.selectedGenreByTab['music'] || '';
  const heading = state.searchQuery ? `Musik · Alben: „${state.searchQuery}“` : 'Musik · Alben';
  const countLabel = `${state.musicAlbums.length.toLocaleString('de-DE')} Alben`;
  const isAlphaSort =
    state.sortMode === 'default' ||
    state.sortMode === 'title_asc' ||
    state.sortMode === 'title_desc' ||
    state.sortMode === 'genre_asc';

  main.innerHTML = `
    <div class="filter-bar">
      <div class="filter-left">
        <h1 class="view-heading">${esc(heading)}</h1>
        <span class="shelf-count">${esc(countLabel)}</span>
      </div>
      <div class="filter-controls">
        <button class="pill-btn" data-music-mode="artists" data-focusable>🎤 Interpreten</button>
        <button class="pill-btn active" data-music-mode="albums" data-focusable>💿 Alben</button>
        ${
          genres.length > 0
            ? `<select id="flt-genre" class="filter-select" data-focusable aria-label="Genre">
                 <option value="">🎸 Alle Genres (${genres.length})</option>
                 ${genres
                   .map(
                     (g) =>
                       `<option value="${esc(g.genre)}" ${activeGenre === g.genre ? 'selected' : ''}>${esc(g.genre)} (${g.count})</option>`,
                   )
                   .join('')}
               </select>`
            : `<button id="flt-index-tags" class="pill-btn" data-focusable>Tags laden</button>`
        }
        <select id="flt-sort" class="filter-select" data-focusable aria-label="Sortierung">
          <option value="default" ${state.sortMode === 'default' || state.sortMode === 'title_asc' ? 'selected' : ''}>Album A–Z</option>
          <option value="title_desc" ${state.sortMode === 'title_desc' ? 'selected' : ''}>Album Z–A</option>
          <option value="genre_asc" ${state.sortMode === 'genre_asc' ? 'selected' : ''}>Interpret A–Z</option>
          <option value="year_desc" ${state.sortMode === 'year_desc' ? 'selected' : ''}>Neueste (Jahr)</option>
          <option value="episodes_desc" ${state.sortMode === 'episodes_desc' ? 'selected' : ''}>Meiste Titel</option>
        </select>
      </div>
    </div>
    ${
      state.musicAlbums.length === 0
        ? `<div class="empty-state">
             <p>Noch keine Alben aus MP3/FLAC-Tags geladen (Hintergrund-Indexer läuft automatisch).</p>
             <button id="empty-index-tags" class="btn-primary" style="margin-top:14px" data-focusable>Musik-Tags jetzt einlesen</button>
           </div>`
        : '<div id="catalog-grid" class="media-grid"></div><div id="catalog-sentinel" class="scroll-sentinel"></div>'
    }
  `;

  wireCatalogFilterControls(main, 'music', true);

  if (state.musicAlbums.length > 0) {
    mountAutoScrollGrid({
      gridEl: document.getElementById('catalog-grid')!,
      sentinelEl: document.getElementById('catalog-sentinel')!,
      items: state.musicAlbums,
      getTitle: (a) => (state.sortMode === 'genre_asc' ? a.artist : a.album),
      renderCard: (a) => renderMusicAlbumCard(a),
      showAzBar: isAlphaSort,
    });
  }
}

function renderGroupedBooksView(): void {
  disconnectGridObserver();
  const main = document.getElementById('main-content')!;
  const data = state.bookCatalog;
  if (!data) return;

  const heading = state.searchQuery ? `Bücher · Suche: „${state.searchQuery}“` : 'Bücher';
  const groupUnit = state.bookGroupMode === 'author' ? 'Autoren' : 'Reihen';
  const countLabel = `${data.total_books.toLocaleString('de-DE')} Bücher → ${data.series_count.toLocaleString('de-DE')} ${groupUnit} · ${data.total_entries.toLocaleString('de-DE')} Einträge`;
  const isAlphaSort = state.sortMode === 'title_asc' || state.sortMode === 'title_desc';

  main.innerHTML = `
    <div class="filter-bar">
      <div class="filter-left">
        <h1 class="view-heading">${esc(heading)}</h1>
        <span class="shelf-count">${esc(countLabel)}</span>
      </div>
      <div class="filter-controls">
        <button class="pill-btn ${state.bookGroupMode === 'series' ? 'active' : ''}" data-book-mode="series" data-focusable>📚 Buchreihen</button>
        <button class="pill-btn ${state.bookGroupMode === 'author' ? 'active' : ''}" data-book-mode="author" data-focusable>✍ Nach Autor</button>
        <button class="pill-btn ${state.bookGroupMode === 'none' ? 'active' : ''}" data-book-mode="none" data-focusable>📄 Einzeln</button>
        <select id="flt-sort" class="filter-select" data-focusable aria-label="Sortierung">
          <option value="default" ${state.sortMode === 'default' ? 'selected' : ''}>Standard (Reihen nach Umfang)</option>
          <option value="title_asc" ${state.sortMode === 'title_asc' ? 'selected' : ''}>Titel A–Z</option>
          <option value="title_desc" ${state.sortMode === 'title_desc' ? 'selected' : ''}>Titel Z–A</option>
          <option value="episodes_desc" ${state.sortMode === 'episodes_desc' ? 'selected' : ''}>Meiste Bände</option>
          <option value="rating_desc" ${state.sortMode === 'rating_desc' ? 'selected' : ''}>Bestbewertet</option>
          <option value="added_desc" ${state.sortMode === 'added_desc' ? 'selected' : ''}>Zuletzt hinzugefügt</option>
        </select>
        ${renderRatingFilterSelect()}
      </div>
    </div>
    ${
      state.bookCatalogEntries.length === 0
        ? '<div class="empty-state">Keine Bücher oder Buchreihen für diesen Filter gefunden.</div>'
        : '<div id="catalog-grid" class="media-grid"></div><div id="catalog-sentinel" class="scroll-sentinel"></div>'
    }
  `;

  wireCatalogFilterControls(main, 'book', false);

  if (state.bookCatalogEntries.length > 0) {
    mountAutoScrollGrid({
      gridEl: document.getElementById('catalog-grid')!,
      sentinelEl: document.getElementById('catalog-sentinel')!,
      items: state.bookCatalogEntries,
      getTitle: (e) => (e.entry_type === 'group' ? e.group.title : e.item.title),
      renderCard: (e) =>
        e.entry_type === 'group' ? renderBookGroupCard(e.group) : renderMediaCard(e.item, 'poster'),
      showAzBar: isAlphaSort,
    });
  }
}

// ============================================================================
// CATEGORY / SEARCH GRID VIEW (WITH CRUNCHYROLL-STYLE FRANCHISE GROUPING!)
// ============================================================================
type CatalogGridEntry =
  | { kind: 'franchise'; fr: FranchiseSummary; sortTitle: string; genre: string; year: number; rating: number; count: number }
  | { kind: 'item'; item: MediaItemSummary; sortTitle: string; genre: string; year: number; rating: number; count: number };

function toCatalogItemEntry(it: MediaItemSummary): CatalogGridEntry {
  return {
    kind: 'item',
    item: it,
    sortTitle: it.sort_title.toLowerCase(),
    genre: (it.genres[0] ?? 'zzz').toLowerCase(),
    year: it.release_year ?? 0,
    rating: it.rating?.score_10 ?? 0,
    count: it.episode_count || it.file_count,
  };
}

function compareCatalogEntries(a: CatalogGridEntry, b: CatalogGridEntry, sortMode: string): number {
  switch (sortMode) {
    case 'title_desc':
      return b.sortTitle.localeCompare(a.sortTitle, 'de');
    case 'genre_asc':
      return a.genre.localeCompare(b.genre, 'de') || a.sortTitle.localeCompare(b.sortTitle, 'de');
    case 'year_desc':
      return b.year - a.year || a.sortTitle.localeCompare(b.sortTitle, 'de');
    case 'rating_desc':
      return b.rating - a.rating || a.sortTitle.localeCompare(b.sortTitle, 'de');
    case 'episodes_desc':
      return b.count - a.count || a.sortTitle.localeCompare(b.sortTitle, 'de');
    default:
      return a.sortTitle.localeCompare(b.sortTitle, 'de');
  }
}

function buildCatalogEntries(supportsFranchiseGrouping: boolean): CatalogGridEntry[] {
  if (!supportsFranchiseGrouping || !state.groupFranchises || state.franchises.length === 0) {
    return state.catalogItems.map(toCatalogItemEntry);
  }

  const visibleItemIds = new Set(state.catalogItems.map((i) => i.id));
  const claimedItemIds = new Set<string>();
  const entries: CatalogGridEntry[] = [];

  for (const fr of state.franchises) {
    const matching = fr.items.filter((i) => visibleItemIds.has(i.id));
    if (matching.length < 2 && !(matching.length >= 1 && fr.kinds.length > 1)) continue;
    for (const it of matching) claimedItemIds.add(it.id);
    const firstGenre = fr.items.find((i) => i.genres.length > 0)?.genres[0] ?? 'zzz';
    entries.push({
      kind: 'franchise',
      fr,
      sortTitle: fr.title.toLowerCase(),
      genre: firstGenre.toLowerCase(),
      year: fr.year_end ?? fr.year_start ?? 0,
      rating: fr.average_rating ?? 0,
      count: fr.total_episodes || fr.item_count,
    });
  }

  for (const it of state.catalogItems) {
    if (!claimedItemIds.has(it.id)) entries.push(toCatalogItemEntry(it));
  }
  entries.sort((a, b) => compareCatalogEntries(a, b, state.sortMode));
  return entries;
}

function getCatalogCardShape(tab: TabKey): 'poster' | 'square' | 'photo' {
  if (tab === 'photo' || tab === 'home_video' || tab === 'music_video') return 'photo';
  if (tab === 'music' || tab === 'audiobook' || tab === 'audio') return 'square';
  return 'poster';
}

function renderCatalogGenreControl(supportsGenres: boolean, availableGenres: GenreCount[], activeGenre: string): string {
  if (supportsGenres && availableGenres.length > 0) {
    return `<select id="flt-genre" class="filter-select" data-focusable aria-label="Genre filtern">
      <option value="">🎭 Alle Genres (${availableGenres.length})</option>
      ${availableGenres
        .map(
          (g) =>
            `<option value="${esc(g.genre)}" ${activeGenre === g.genre ? 'selected' : ''}>${esc(g.genre)} (${g.count})</option>`,
        )
        .join('')}
    </select>`;
  }
  if (state.tab === 'music') {
    return '<button id="flt-index-tags" class="pill-btn" data-focusable title="Alben & Genres aus MP3/FLAC-Tags einlesen">Genres/Alben laden</button>';
  }
  return '';
}

function renderCatalogModeControls(supportsFranchiseGrouping: boolean): string {
  const parts: string[] = [];
  if (state.tab === 'music') {
    parts.push(
      '<button class="pill-btn active" data-music-mode="artists" data-focusable>🎤 Interpreten</button>',
      '<button class="pill-btn" data-music-mode="albums" data-focusable>💿 Alben</button>',
    );
  }
  if (state.tab === 'book') {
    parts.push(
      '<button class="pill-btn" data-book-mode="series" data-focusable>📚 Buchreihen</button>',
      '<button class="pill-btn" data-book-mode="author" data-focusable>✍ Nach Autor</button>',
      '<button class="pill-btn active" data-book-mode="none" data-focusable>📄 Einzeln</button>',
    );
  }
  if (supportsFranchiseGrouping) {
    parts.push(
      `<button id="flt-group" class="pill-btn ${state.groupFranchises ? 'active' : ''}" data-focusable>📚 Reihen gruppieren</button>`,
    );
  }
  return parts.join('');
}

function renderCatalogSortSelect(supportsGenres: boolean): string {
  const options: Array<[string, string]> = [
    ['default', 'Standard (A–Z / Fotos neu)'],
    ['title_asc', 'Titel A–Z'],
    ['title_desc', 'Titel Z–A'],
    ...(supportsGenres ? ([['genre_asc', 'Genre A–Z']] as Array<[string, string]>) : []),
    ['episodes_desc', 'Meiste Episoden / Dateien'],
    ['year_desc', 'Neueste (Jahr)'],
    ['rating_desc', 'Bestbewertet'],
    ['added_desc', 'Zuletzt hinzugefügt'],
  ];
  return `<select id="flt-sort" class="filter-select" data-focusable aria-label="Sortierung">
    ${options
      .map(([val, label]) => `<option value="${val}" ${state.sortMode === val ? 'selected' : ''}>${label}</option>`)
      .join('')}
  </select>`;
}

function renderCatalogView(): void {
  const main = document.getElementById('main-content')!;
  const tabLabel = TABS.find((t) => t.key === state.tab)?.label ?? 'Katalog';
  const heading = state.searchQuery
    ? `Suche: „${state.searchQuery}“` + (state.tab !== 'home' ? ` in ${tabLabel}` : '')
    : tabLabel;

  const shape = getCatalogCardShape(state.tab);
  const supportsFranchiseGrouping = state.searchQuery.length === 0 && FRANCHISE_TABS.has(state.tab);
  const entries = buildCatalogEntries(supportsFranchiseGrouping);
  const groupedCount = entries.filter((e) => e.kind === 'franchise').length;
  const countLabel =
    groupedCount > 0
      ? `${entries.length.toLocaleString('de-DE')} Einträge (${groupedCount} Reihen gebündelt)`
      : `${entries.length.toLocaleString('de-DE')} Treffer`;

  const isAlphaSort =
    state.sortMode === 'title_asc' ||
    state.sortMode === 'title_desc' ||
    (state.sortMode === 'default' && !['photo', 'home_video', 'audio', 'home'].includes(state.tab));

  const supportsGenres = GENRE_TABS.has(state.tab);
  const availableGenres = supportsGenres ? state.genresByKind[state.tab] ?? [] : [];
  const activeGenre = supportsGenres ? state.selectedGenreByTab[state.tab] || '' : '';

  disconnectGridObserver();
  main.innerHTML = `
    <div class="filter-bar">
      <div class="filter-left">
        <h1 class="view-heading">${esc(heading)}</h1>
        <span class="shelf-count">${esc(countLabel)}</span>
      </div>
      <div class="filter-controls">
        ${renderCatalogModeControls(supportsFranchiseGrouping)}
        ${renderCatalogGenreControl(supportsGenres, availableGenres, activeGenre)}
        ${renderCatalogSortSelect(supportsGenres)}
        ${renderRatingFilterSelect()}
        <button id="flt-online" class="pill-btn ${state.hideOffline ? 'active' : ''}" data-focusable>● Nur Online</button>
      </div>
    </div>
    ${
      entries.length === 0
        ? '<div class="empty-state">Keine Einträge für diesen Filter gefunden.</div>'
        : '<div id="catalog-grid" class="media-grid"></div><div id="catalog-sentinel" class="scroll-sentinel"></div>'
    }
  `;

  wireCatalogFilterControls(main, state.tab, true);

  if (entries.length > 0) {
    mountAutoScrollGrid({
      gridEl: document.getElementById('catalog-grid')!,
      sentinelEl: document.getElementById('catalog-sentinel')!,
      items: entries,
      getTitle: (e) => (e.kind === 'franchise' ? e.fr.title : e.item.title),
      renderCard: (e) =>
        e.kind === 'franchise' ? renderFranchiseCard(e.fr) : renderMediaCard(e.item, shape),
      showAzBar: isAlphaSort,
    });
  }
}

// ============================================================================
// MEDIA DETAIL MODAL (PROFILES, WATCHLISTS, CO-WATCH SCORING, KIDS APPROVAL)
// ============================================================================
async function openMediaDetail(mediaId: string): Promise<void> {
  try {
    const prevId = state.openDetail?.item.id;
    const [detail, playlists] = await Promise.all([
      api.getMediaDetail(mediaId),
      api.listPlaylists().catch(() => null),
    ]);
    state.openFranchiseKey = null;
    state.openDetail = detail;
    if (prevId !== mediaId) {
      state.artistTrackGenre = '';
    }
    if (playlists) state.playlistsData = playlists;
    state.selectedSeasonIdx = 0;
    renderDetailModal();
    document.getElementById('detail-backdrop')!.classList.remove('hidden');
  } catch (err) {
    showToast(`Fehler beim Laden: ${(err as Error).message}`);
  }
}

function closeDetail(): void {
  disconnectPhotoObserver();
  destroyModalAzRail();
  state.openDetail = null;
  state.openFranchiseKey = null;
  document.getElementById('detail-backdrop')!.classList.add('hidden');
}

interface EnrichedMusicTrack {
  f: MediaFileRecord;
  meta: ReturnType<typeof parseMusicFileMeta>;
  title: string;
  album: string;
  genre: string;
  year: number;
  disc: number;
  track: number;
}

interface DetailMediaContentResult {
  html: string;
  musicDisplayFiles: MediaFileRecord[];
  musicGroupStartIndex: Map<string, number>;
}

const COVER_KIND_LABELS: Record<string, string> = {
  movie: 'Filme',
  series: 'Serien',
  anime: 'Anime',
  music: 'Musik',
  book: 'Bücher (.epub)',
  audiobook: 'Hörbücher',
};

function renderDetailPrimaryAction(detail: MediaItemDetail): string {
  const { item } = detail;
  if (item.kind === 'photo') {
    return detail.files.length > 0
      ? `<button id="dt-open-lb" class="btn-primary" data-focusable>🖼 Diashow / Lightbox (${detail.files.length} Fotos)</button>`
      : '';
  }
  if (item.kind === 'music' || item.kind === 'audiobook' || item.kind === 'audio') {
    const unit = item.kind === 'audio' ? 'Aufnahmen' : 'Tracks';
    return detail.files.length > 0
      ? `<button id="dt-play-audio-all" class="btn-primary" data-focusable>▶ Abspielen (${detail.files.length} ${unit})</button>`
      : '';
  }
  if (item.kind === 'book' && detail.files[0]) {
    const f = detail.files[0];
    const pct = Math.round(item.latest_progress?.progress_percent ?? 0);
    const readLabel = pct > 0 && pct < 98 ? `📖 Weiterlesen (${pct} %)` : '📖 Jetzt im Browser lesen';
    if (f.extension.toLowerCase() === 'epub') {
      return `<button id="dt-read-epub" class="btn-primary" data-focusable>${readLabel}</button>
              <a class="btn-secondary" style="text-decoration:none" href="${streamUrl(f.id)}" target="_blank" rel="noopener noreferrer" download="${esc(f.file_name)}" data-focusable>⬇ .EPUB</a>`;
    }
    return `<a class="btn-primary" style="text-decoration:none" href="${streamUrl(f.id)}" target="_blank" rel="noopener noreferrer" download="${esc(f.file_name)}" data-focusable>📖 Buch öffnen / laden (.${esc(f.extension)})</a>`;
  }
  if (detail.seasons.length > 0 && detail.seasons[0].episodes[0]?.files[0]) {
    return '<button id="dt-play-primary" class="btn-primary" data-focusable>▶ Weiter / Episode 1 starten</button>';
  }
  return detail.files[0]
    ? '<button id="dt-play-primary" class="btn-primary" data-focusable>▶ Jetzt abspielen</button>'
    : '';
}

function renderDetailEpisodesSection(detail: MediaItemDetail): string {
  const season = detail.seasons[state.selectedSeasonIdx] ?? detail.seasons[0];
  const seasonOptions = detail.seasons
    .map(
      (s, idx) =>
        `<option value="${idx}" ${idx === state.selectedSeasonIdx ? 'selected' : ''}>${esc(s.title || `Staffel ${s.season_number}`)} (${s.episodes.length} Ep.)</option>`,
    )
    .join('');
  const epRows = season.episodes
    .map((ep, idx) =>
      renderEpisodeRowHtml(ep, {
        playAttr: 'data-play-ep-idx',
        idx,
        detailedMeta: true,
        showWatchedToggle: true,
      }),
    )
    .join('');
  return `
    <div class="panel-card">
      <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap">
        <h3>Episoden</h3>
        <select id="dt-season-select" class="filter-select" data-focusable>${seasonOptions}</select>
      </div>
      <div class="episode-list">${epRows}</div>
    </div>
  `;
}

function renderDetailPhotoSection(detail: MediaItemDetail): string {
  const pairedCount = detail.files.filter((f) => f.companion_preview_path).length;
  const rawOnlyCount = detail.files.filter(
    (f) => f.media_role === 'raw_master' && !f.companion_preview_path,
  ).length;
  return `
    <div class="panel-card">
      <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px">
        <h3>Fotos (${detail.files.length.toLocaleString('de-DE')} Aufnahmen · null JPEG-Duplikate)</h3>
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          ${pairedCount > 0 ? `<span class="badge badge-online">${pairedCount.toLocaleString('de-DE')} RAW+JPG gepaart</span>` : ''}
          ${rawOnlyCount > 0 ? `<span class="badge">${rawOnlyCount.toLocaleString('de-DE')} RAW-only (CR3-Vorschau)</span>` : ''}
        </div>
      </div>
      <div id="dt-photo-grid" class="photo-grid"></div>
      <div id="dt-photo-sentinel" class="scroll-sentinel"></div>
    </div>
  `;
}

function renderDetailHomeVideoSection(detail: MediaItemDetail): string {
  const tiles = detail.files
    .map(
      (f, idx) => `
        <button class="photo-tile" data-play-clip-idx="${idx}" data-focusable title="${esc(f.file_name)}">
          <img src="${previewUrl(f.id, 360)}" loading="lazy" decoding="async" alt="${esc(f.file_name)}" />
          <span class="photo-tile-badge" style="left:6px;right:auto;background:rgba(229,9,20,0.88);border-color:transparent">▶ ${esc(f.file_name.replace(/\.[^.]+$/, ''))}</span>
          <span class="photo-tile-badge">${formatBytes(f.size_bytes)}</span>
        </button>
      `,
    )
    .join('');
  return `
    <div class="panel-card">
      <h3>Kamera-Videos (${detail.files.length} ${detail.files.length === 1 ? 'Clip' : 'Clips'})</h3>
      <div class="photo-grid">${tiles}</div>
    </div>
  `;
}

function enrichMusicTracks(files: MediaFileRecord[]): EnrichedMusicTrack[] {
  return files.map((f) => {
    const meta = parseMusicFileMeta(f);
    return {
      f,
      meta,
      title: meta.title || f.file_name.replace(/\.[^.]+$/, ''),
      album: meta.album || 'Einzeltitel / Ohne Album',
      genre: meta.genre || 'Unbekanntes Genre',
      year: meta.year ?? 0,
      disc: f.disc_number ?? 1,
      track: f.track_number ?? 9999,
    };
  });
}

function renderMusicTrackRow(
  e: EnrichedMusicTrack,
  item: MediaItemSummary,
  audioSt: ReturnType<UniversalPlayerController['getAudioState']>,
  displayIdx: number,
): string {
  const isPlaying = audioSt.active && audioSt.fileId === e.f.id;
  const numPrefix =
    (e.f.disc_number && e.f.disc_number > 1 ? `CD${e.f.disc_number} · ` : '') +
    (e.f.track_number ? `${String(e.f.track_number).padStart(2, '0')} · ` : '');
  const thumbSrc = e.meta.has_cover
    ? previewUrl(e.f.id, 120)
    : artworkUrl(item.id, 'poster', item.updated_at, 120);
  const btnLabel = isPlaying ? (audioSt.playing ? '♫ Läuft' : '▶ Weiter') : '▶ Abspielen';

  return `
    <div class="track-row music-track-row${isPlaying ? ' is-playing' : ''}${isPlaying && !audioSt.playing ? ' is-paused' : ''}" data-track-file-id="${esc(e.f.id)}">
      <div class="track-thumb-wrap">
        <img src="${thumbSrc}" loading="lazy" decoding="async" alt="" data-img-fallback="hide" />
        <span class="track-eq" aria-hidden="true">♫</span>
      </div>
      <div class="episode-main">
        <div class="episode-title">${esc(numPrefix + e.title)}</div>
        <div class="episode-sub">
          ${e.meta.album ? `<span>💿 ${esc(e.meta.album)}</span>` : ''}
          ${e.meta.genre ? `<span>🎸 ${esc(e.meta.genre)}</span>` : ''}
          ${e.meta.year ? `<span>${e.meta.year}</span>` : ''}
          <span>${esc(e.f.extension.toUpperCase())}</span>
          <span>${formatBytes(e.f.size_bytes)}</span>
        </div>
      </div>
      <button class="pill-btn${isPlaying ? ' active' : ''}" data-play-track-idx="${displayIdx}" data-focusable>${btnLabel}</button>
    </div>
  `;
}

function appendOrderedMusicRows(
  tracks: EnrichedMusicTrack[],
  item: MediaItemSummary,
  audioSt: ReturnType<UniversalPlayerController['getAudioState']>,
  orderedFiles: MediaFileRecord[],
): string {
  return tracks
    .map((t) => {
      const idx = orderedFiles.length;
      orderedFiles.push(t.f);
      return renderMusicTrackRow(t, item, audioSt, idx);
    })
    .join('');
}

function renderMusicGroupedByAlbum(
  filtered: EnrichedMusicTrack[],
  item: MediaItemSummary,
  audioSt: ReturnType<UniversalPlayerController['getAudioState']>,
  orderedFiles: MediaFileRecord[],
  groupStartIndex: Map<string, number>,
): string {
  const byAlbum = new Map<string, EnrichedMusicTrack[]>();
  for (const e of filtered) {
    const list = byAlbum.get(e.album) ?? [];
    list.push(e);
    byAlbum.set(e.album, list);
  }
  const albumGroups = Array.from(byAlbum.entries()).sort((a, b) => {
    if (a[0] === 'Einzeltitel / Ohne Album') return 1;
    if (b[0] === 'Einzeltitel / Ohne Album') return -1;
    const ya = Math.max(...a[1].map((x) => x.year));
    const yb = Math.max(...b[1].map((x) => x.year));
    return ya !== yb ? yb - ya : a[0].localeCompare(b[0], 'de');
  });

  return albumGroups
    .map(([albumName, tracks]) => {
      tracks.sort((a, b) => a.disc - b.disc || a.track - b.track || a.title.localeCompare(b.title, 'de'));
      const groupKey = `alb:${albumName}`;
      groupStartIndex.set(groupKey, orderedFiles.length);
      const coverTrack = tracks.find((t) => t.meta.has_cover);
      const groupCover = coverTrack
        ? previewUrl(coverTrack.f.id, 180)
        : artworkUrl(item.id, 'poster', item.updated_at, 180);
      const yearVal = Math.max(...tracks.map((t) => t.year));
      const genreVal = tracks.find((t) => t.meta.genre)?.meta.genre;
      const rowsHtml = appendOrderedMusicRows(tracks, item, audioSt, orderedFiles);
      return `
        <div class="music-group-block" data-album-name="${esc(albumName)}">
          <div class="music-group-header">
            <div class="music-group-left">
              <img class="music-group-cover" src="${groupCover}" loading="lazy" decoding="async" alt="${esc(albumName)}" data-img-fallback="hide" />
              <div class="music-group-meta">
                <div class="music-group-title">${esc(albumName)}</div>
                <div class="music-group-sub">
                  <span>${tracks.length} Titel</span>
                  ${yearVal > 0 ? `<span>· ${yearVal}</span>` : ''}
                  ${genreVal ? `<span>· ${esc(genreVal)}</span>` : ''}
                </div>
              </div>
            </div>
            <button class="pill-btn" data-play-group-key="${esc(groupKey)}" data-focusable>▶ Album</button>
          </div>
          <div class="track-list">${rowsHtml}</div>
        </div>
      `;
    })
    .join('');
}

function renderMusicGroupedByGenre(
  filtered: EnrichedMusicTrack[],
  item: MediaItemSummary,
  audioSt: ReturnType<UniversalPlayerController['getAudioState']>,
  orderedFiles: MediaFileRecord[],
  groupStartIndex: Map<string, number>,
): string {
  const byGenre = new Map<string, EnrichedMusicTrack[]>();
  for (const e of filtered) {
    const list = byGenre.get(e.genre) ?? [];
    list.push(e);
    byGenre.set(e.genre, list);
  }
  const genreGroups = Array.from(byGenre.entries()).sort((a, b) => {
    if (a[0] === 'Unbekanntes Genre') return 1;
    if (b[0] === 'Unbekanntes Genre') return -1;
    return a[0].localeCompare(b[0], 'de');
  });

  return genreGroups
    .map(([genreName, tracks]) => {
      tracks.sort(
        (a, b) =>
          a.album.localeCompare(b.album, 'de') ||
          a.disc - b.disc ||
          a.track - b.track ||
          a.title.localeCompare(b.title, 'de'),
      );
      const groupKey = `gen:${genreName}`;
      groupStartIndex.set(groupKey, orderedFiles.length);
      const rowsHtml = appendOrderedMusicRows(tracks, item, audioSt, orderedFiles);
      return `
        <div class="music-group-block">
          <div class="music-group-header compact">
            <div class="music-group-meta">
              <div class="music-group-title">🎸 ${esc(genreName)}</div>
              <div class="music-group-sub"><span>${tracks.length} Titel</span></div>
            </div>
            <button class="pill-btn" data-play-group-key="${esc(groupKey)}" data-focusable>▶ Genre</button>
          </div>
          <div class="track-list">${rowsHtml}</div>
        </div>
      `;
    })
    .join('');
}

function renderDetailMusicSection(detail: MediaItemDetail): DetailMediaContentResult {
  const { item } = detail;
  const audioSt = player.getAudioState();
  const enriched = enrichMusicTracks(detail.files);
  const genreCounts = new Map<string, number>();
  for (const e of enriched) {
    if (e.meta.genre) genreCounts.set(e.meta.genre, (genreCounts.get(e.meta.genre) ?? 0) + 1);
  }
  const artistGenres = Array.from(genreCounts.entries()).sort((a, b) => b[1] - a[1]);
  const filtered = state.artistTrackGenre
    ? enriched.filter((e) => e.meta.genre === state.artistTrackGenre)
    : enriched;

  const orderedFiles: MediaFileRecord[] = [];
  const groupStartIndex = new Map<string, number>();
  let listHtml = '';

  if (state.artistTrackSort === 'album') {
    listHtml = renderMusicGroupedByAlbum(filtered, item, audioSt, orderedFiles, groupStartIndex);
  } else if (state.artistTrackSort === 'genre') {
    listHtml = renderMusicGroupedByGenre(filtered, item, audioSt, orderedFiles, groupStartIndex);
  } else {
    const sorted = [...filtered].sort((a, b) => {
      if (state.artistTrackSort === 'year_desc') {
        return b.year - a.year || a.album.localeCompare(b.album, 'de') || a.title.localeCompare(b.title, 'de');
      }
      return a.title.localeCompare(b.title, 'de');
    });
    const rowsHtml = appendOrderedMusicRows(sorted, item, audioSt, orderedFiles);
    listHtml = `<div id="dt-flat-track-list" class="track-list">${rowsHtml}</div>`;
  }

  const genrePillsHtml =
    artistGenres.length >= 2
      ? `<div class="music-genre-pills">
           <button type="button" class="pill-btn sm${state.artistTrackGenre === '' ? ' active' : ''}" data-artist-genre="" data-focusable>Alle (${enriched.length})</button>
           ${artistGenres
             .map(
               ([g, cnt]) =>
                 `<button type="button" class="pill-btn sm${state.artistTrackGenre === g ? ' active' : ''}" data-artist-genre="${esc(g)}" data-focusable>${esc(g)} (${cnt})</button>`,
             )
             .join('')}
         </div>`
      : '';

  const html = `
    <div class="panel-card">
      <div class="music-toolbar">
        <h3>Titel (${orderedFiles.length}${orderedFiles.length !== detail.files.length ? ` / ${detail.files.length}` : ''})</h3>
        <div class="music-toolbar-controls">
          <select id="dt-music-sort" class="filter-select" data-focusable aria-label="Titel sortieren">
            <option value="album" ${state.artistTrackSort === 'album' ? 'selected' : ''}>💿 Nach Album gruppiert</option>
            <option value="genre" ${state.artistTrackSort === 'genre' ? 'selected' : ''}>🎸 Nach Genre gruppiert</option>
            <option value="title_asc" ${state.artistTrackSort === 'title_asc' ? 'selected' : ''}>🔤 Titel A–Z</option>
            <option value="year_desc" ${state.artistTrackSort === 'year_desc' ? 'selected' : ''}>📅 Jahr (neueste)</option>
          </select>
        </div>
      </div>
      ${genrePillsHtml}
      ${listHtml || '<div class="empty-state">Keine Titel für dieses Genre gefunden.</div>'}
    </div>
  `;
  return { html, musicDisplayFiles: orderedFiles, musicGroupStartIndex: groupStartIndex };
}

function renderDetailSimpleAudioSection(detail: MediaItemDetail): string {
  const audioSt = player.getAudioState();
  const rows = detail.files
    .map((f, idx) => {
      const isPlaying = audioSt.active && audioSt.fileId === f.id;
      const label =
        (f.disc_number ? `CD${f.disc_number} · ` : '') +
        (f.track_number ? `${String(f.track_number).padStart(2, '0')} · ` : '') +
        f.file_name.replace(/\.[^.]+$/, '');
      const btnLabel = isPlaying ? (audioSt.playing ? '♫ Läuft' : '▶ Weiter') : '▶ Abspielen';
      return `
        <div class="track-row${isPlaying ? ' is-playing' : ''}" data-track-file-id="${esc(f.id)}">
          <div class="episode-main">
            <div class="episode-title">${esc(label)}</div>
            <div class="episode-sub"><span>${esc(f.extension.toUpperCase())}</span><span>${formatBytes(f.size_bytes)}</span></div>
          </div>
          <button class="pill-btn${isPlaying ? ' active' : ''}" data-play-track-idx="${idx}" data-focusable>${btnLabel}</button>
        </div>
      `;
    })
    .join('');
  const heading = detail.item.kind === 'audiobook' ? 'Kapitel / Teile' : 'Audio-Dateien / Aufnahmen';
  return `<div class="panel-card"><h3>${heading} (${detail.files.length})</h3><div class="track-list">${rows}</div></div>`;
}

function renderDetailBookSection(detail: MediaItemDetail): string {
  const f = detail.files[0];
  const pct = Math.round(detail.item.latest_progress?.progress_percent ?? 0);
  return `
    <div class="panel-card">
      <h3>Lesefortschritt & Datei</h3>
      <div class="form-row">
        <span style="min-width:110px;color:#a5adbe">Fortschritt: <b id="bk-pct-val">${pct} %</b></span>
        <input id="bk-pct-slider" class="rating-slider" type="range" min="0" max="100" step="1" value="${pct}" />
        <button id="bk-save-prog" class="pill-btn" data-focusable>Stand speichern</button>
      </div>
      <div class="episode-sub"><span>${esc(f.file_name)}</span><span>${formatBytes(f.size_bytes)}</span></div>
    </div>
  `;
}

function renderDetailMovieFilesSection(detail: MediaItemDetail): string {
  const rows = detail.files
    .map(
      (f) => `
        <div class="track-row">
          <div class="episode-main">
            <div class="episode-title">${esc(f.file_name)}</div>
            <div class="episode-sub">
              <span>${esc(f.extension.toUpperCase())}</span>
              ${f.resolution_label ? `<span>${esc(f.resolution_label)}</span>` : ''}
              ${f.video_codec_hint ? `<span>${esc(f.video_codec_hint.toUpperCase())}</span>` : ''}
              ${f.source_hint ? `<span>${esc(f.source_hint.toUpperCase())}</span>` : ''}
              ${f.edition_tag ? `<span>${esc(f.edition_tag)}</span>` : ''}
              <span>${formatBytes(f.size_bytes)}</span>
            </div>
          </div>
          <button class="pill-btn" data-play-file-id="${esc(f.id)}" data-focusable>▶ Play</button>
        </div>
      `,
    )
    .join('');
  return `<div class="panel-card"><h3>Dateien</h3><div class="track-list">${rows}</div></div>`;
}

function renderDetailMediaContent(detail: MediaItemDetail): DetailMediaContentResult {
  const empty: DetailMediaContentResult = {
    html: '',
    musicDisplayFiles: detail.files,
    musicGroupStartIndex: new Map<string, number>(),
  };
  if (detail.seasons.length > 0) return { ...empty, html: renderDetailEpisodesSection(detail) };
  if (detail.item.kind === 'photo') return { ...empty, html: renderDetailPhotoSection(detail) };
  if (detail.item.kind === 'home_video') return { ...empty, html: renderDetailHomeVideoSection(detail) };
  if (detail.item.kind === 'music') return renderDetailMusicSection(detail);
  if (detail.item.kind === 'audiobook' || detail.item.kind === 'audio') {
    return { ...empty, html: renderDetailSimpleAudioSection(detail) };
  }
  if (detail.item.kind === 'book' && detail.files[0]) {
    return { ...empty, html: renderDetailBookSection(detail) };
  }
  if (detail.files.length > 0) return { ...empty, html: renderDetailMovieFilesSection(detail) };
  return empty;
}

function renderDetailPrefsSection(detail: MediaItemDetail): string {
  const { item, preferences } = detail;
  if (item.kind !== 'movie' && item.kind !== 'series' && item.kind !== 'anime') return '';
  return `
    <div class="panel-card">
      <h3>Sprach- & Untertitel-Automatik (pro Titel/Serie)</h3>
      <div class="form-row">
        <label style="font-size:0.84rem;color:#a5adbe;display:flex;align-items:center;gap:8px">
          Audio
          <select id="pref-audio" class="filter-select" data-focusable>
            <option value="">Standard</option>
            <option value="deu" ${preferences?.preferred_audio_lang === 'deu' ? 'selected' : ''}>Deutsch (deu)</option>
            <option value="jpn" ${preferences?.preferred_audio_lang === 'jpn' ? 'selected' : ''}>Japanisch (jpn)</option>
            <option value="eng" ${preferences?.preferred_audio_lang === 'eng' ? 'selected' : ''}>Englisch (eng)</option>
          </select>
        </label>
        <label style="font-size:0.84rem;color:#a5adbe;display:flex;align-items:center;gap:8px">
          Untertitel
          <select id="pref-sub" class="filter-select" data-focusable>
            <option value="">Standard</option>
            <option value="off" ${preferences?.preferred_sub_lang === 'off' ? 'selected' : ''}>Aus</option>
            <option value="deu" ${preferences?.preferred_sub_lang === 'deu' ? 'selected' : ''}>Deutsch (deu)</option>
            <option value="eng" ${preferences?.preferred_sub_lang === 'eng' ? 'selected' : ''}>Englisch (eng)</option>
          </select>
        </label>
        <label style="font-size:0.84rem;color:#a5adbe;display:flex;align-items:center;gap:8px">
          Format
          <select id="pref-fmt" class="filter-select" data-focusable>
            <option value="ass" ${(preferences?.preferred_sub_format ?? 'ass') === 'ass' ? 'selected' : ''}>ASS / SSA bevorzugt (Anime)</option>
            <option value="srt" ${preferences?.preferred_sub_format === 'srt' ? 'selected' : ''}>SRT / VTT</option>
          </select>
        </label>
        <button id="pref-save" class="pill-btn" data-focusable>Speichern</button>
      </div>
    </div>
  `;
}

function renderDetailWatchModeBanner(activeProfile: ProfileRecord | null): string {
  if (!activeProfile) return '';
  if (activeProfile.is_group) {
    return `
      <div class="watch-mode-banner" style="border-color:rgba(192,132,252,0.45);background:rgba(147,51,234,0.12)">
        <span><b>${esc(activeProfile.avatar_key)} Gemeinsamer Verlauf: ${esc(activeProfile.name)}</b> — Solo-Verläufe von ${esc(activeProfile.members.map((m) => m.name).join(' & '))} bleiben unberührt.</span>
      </div>
    `;
  }
  if (activeProfile.linked_groups.length === 0) return '';
  const buttons = activeProfile.linked_groups
    .map(
      (g) =>
        `<button class="pill-btn" data-dt-switch-prof="${esc(g.id)}" style="height:28px;font-size:0.75rem;border-color:${safeCssColor(g.avatar_color)}">Zu ${esc(g.avatar_key)} ${esc(g.name)} wechseln</button>`,
    )
    .join('');
  return `
    <div class="watch-mode-banner">
      <span><b>${esc(activeProfile.avatar_key)} Solo-Verlauf: ${esc(activeProfile.name)}</b> — gemeinsamer Stand (${esc(activeProfile.linked_groups.map((g) => g.name).join(', '))}) bleibt getrennt.</span>
      <div style="display:flex;gap:6px;flex-wrap:wrap">${buttons}</div>
    </div>
  `;
}

function renderDetailFranchiseBanner(item: MediaItemSummary): string {
  if (!item.franchise_key || !item.franchise_title || item.franchise_count < 2) return '';
  return `
    <div class="franchise-banner">
      <span><b>📚 Teil der Reihe: ${esc(item.franchise_title)}</b> (${item.franchise_count} Teile in Watch-Order)</span>
      <button id="dt-open-franchise" class="pill-btn" style="height:30px;font-size:0.78rem;background:rgba(245,158,11,0.25);border-color:rgba(245,158,11,0.65);color:#fef3c7" data-focusable>Ganze Reihe öffnen →</button>
    </div>
  `;
}

function renderDetailKidsApproveHtml(item: MediaItemSummary, activeProfile: ProfileRecord | null): string {
  const kidsProfiles = state.profiles.filter((p) => p.is_kids);
  if (activeProfile?.is_kids || kidsProfiles.length === 0) return '';
  const buttons = kidsProfiles
    .map((kp) => {
      const isAllowed = kp.kids_settings?.allowed_item_ids.includes(item.id) ?? false;
      const isBlocked = kp.kids_settings?.blocked_item_ids.includes(item.id) ?? false;
      const isAllowlistMode = (kp.kids_settings?.policy ?? 'allowlist') === 'allowlist';
      if (isAllowlistMode) {
        const style = isAllowed ? 'background:rgba(22,163,74,0.3);border-color:#4ade80' : '';
        const label = isAllowed
          ? `✓ 🧒 Für ${esc(kp.name)} freigegeben`
          : `🧒 Für ${esc(kp.name)} freigeben`;
        return `<button class="pill-btn ${isAllowed ? 'active' : ''}" style="${style}" data-dt-kids-id="${esc(kp.id)}" data-dt-kids-next="${isAllowed ? 'clear' : 'allow'}" data-focusable>${label}</button>`;
      }
      const label = isBlocked
        ? `🚫 Für ${esc(kp.name)} gesperrt (aufheben)`
        : `🚫 Für ${esc(kp.name)} sperren`;
      return `<button class="pill-btn ${isBlocked ? 'active' : ''}" data-dt-kids-id="${esc(kp.id)}" data-dt-kids-next="${isBlocked ? 'clear' : 'block'}" data-focusable>${label}</button>`;
    })
    .join('');
  return `<div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-top:6px">${buttons}</div>`;
}

function renderCoWatchMemberBox(
  member: Pick<ProfileRef, 'id' | 'name' | 'avatar_key'>,
  existing: ProfileRatingEntry | undefined,
  hidden: boolean,
  compactLabels: boolean,
): string {
  const mScore = existing?.score_10 ?? 0;
  return `
    <div class="cowatch-member-box${hidden ? ' hidden' : ''}" data-cw-box="${esc(member.id)}">
      <div style="display:flex;justify-content:space-between;align-items:center">
        <span style="font-weight:750;font-size:${compactLabels ? '0.88rem' : '0.9rem'}">${esc(member.avatar_key)} ${esc(member.name)}</span>
        <span class="score-display" style="font-size:${compactLabels ? '1rem' : '1.1rem'};min-width:auto" data-cw-val="${esc(member.id)}">${mScore >= 1 ? `★ ${mScore.toFixed(1)}` : '— / 10'}</span>
      </div>
      <input class="rating-slider" type="range" min="0" max="10" step="0.5" value="${mScore}" data-cw-slider="${esc(member.id)}" />
      <div style="display:flex;gap:6px">
        <button type="button" class="pill-btn ${existing?.is_favorite ? 'active' : ''}" style="height:28px;font-size:0.74rem" data-cw-fav="${esc(member.id)}">${compactLabels ? '♥' : '♥ Favorit'}</button>
        <button type="button" class="pill-btn ${existing?.is_masterpiece ? 'active' : ''}" style="height:28px;font-size:0.74rem" data-cw-master="${esc(member.id)}">${compactLabels ? '👑' : '👑 Meisterwerk'}</button>
      </div>
    </div>
  `;
}

function renderDetailHouseholdChips(item: MediaItemSummary): string {
  if (!item.member_ratings || item.member_ratings.length === 0) return '';
  return `
    <div class="household-rating-chips">
      ${item.member_ratings
        .map(
          (mr) => `
        <span class="badge" style="border-color:${safeCssColor(mr.avatar_color)}88">
          <span>${esc(mr.avatar_key)} ${esc(mr.profile_name)}</span>
          ${mr.score_10 != null ? `<b style="color:#f5b82e">★ ${mr.score_10.toFixed(1)}</b>` : ''}
          ${mr.is_favorite ? '<span>♥</span>' : ''}
          ${mr.is_masterpiece ? '<span>👑</span>' : ''}
        </span>
      `,
        )
        .join('')}
    </div>
  `;
}

function renderDetailRatingPanel(
  detail: MediaItemDetail,
  activeProfile: ProfileRecord | null,
  isDuoProfile: boolean,
): string {
  const { item } = detail;
  const scoreVal = item.rating?.score_10 ?? 0;

  if (isDuoProfile && activeProfile) {
    const memberBoxes = activeProfile.members
      .map((m) =>
        renderCoWatchMemberBox(
          m,
          item.member_ratings.find((r) => r.profile_id === m.id),
          false,
          false,
        ),
      )
      .join('');
    return `
      <div class="panel-card">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
          <h3>💑 Gemeinsame Bewertung (${esc(activeProfile.name)})</h3>
          <span id="rt-score-display" class="badge badge-gold" style="font-size:0.86rem;padding:5px 10px">${scoreVal > 0 ? `Ø ★ ${scoreVal.toFixed(1)} / 10` : 'Noch nicht bewertet'}</span>
        </div>
        <div style="font-size:0.8rem;color:#a5adbe">Jede Person vergibt ihre eigene Punktzahl — beide Scores werden in den jeweiligen Einzelprofilen gespeichert!</div>
        <div class="cowatch-grid">${memberBoxes}</div>
        <div class="form-row">
          <input id="rt-notes" class="form-input" placeholder="Gemeinsame Notiz..." value="${esc(item.rating?.notes ?? '')}" />
          <input id="rt-tags" class="form-input" placeholder="Tags (Komma-getrennt)" value="${esc(detail.tags.join(', '))}" />
          <button id="rt-save" class="btn-primary" style="height:38px;padding:0 18px;font-size:0.86rem" data-focusable>Beide Bewertungen speichern</button>
        </div>
      </div>
    `;
  }

  const otherAdults = state.profiles.filter(
    (p) => !p.is_group && !p.is_kids && p.id !== activeProfile?.id,
  );
  const coWatchPicker =
    !activeProfile?.is_kids && otherAdults.length > 0
      ? `
      <div style="padding-top:6px;border-top:1px solid rgba(255,255,255,0.08);display:flex;flex-direction:column;gap:8px">
        <div style="font-size:0.8rem;color:#a5adbe">👥 Gemeinsam geschaut? Weitere Personen direkt mitbewerten (deren Score wird mitgezählt):</div>
        <div style="display:flex;gap:8px;flex-wrap:wrap">
          ${otherAdults
            .map(
              (p) => `<label class="check-chip"><input type="checkbox" data-cowatch-toggle="${esc(p.id)}" /><span>${esc(p.avatar_key)} ${esc(p.name)}</span></label>`,
            )
            .join('')}
        </div>
        <div id="rt-cowatch-extra" class="cowatch-grid hidden">
          ${otherAdults
            .map((p) =>
              renderCoWatchMemberBox(
                p,
                item.member_ratings.find((r) => r.profile_id === p.id),
                true,
                true,
              ),
            )
            .join('')}
        </div>
      </div>
    `
      : '';

  return `
    <div class="panel-card">
      <h3>Eigene Bewertung & Notizen ${activeProfile ? `(${esc(activeProfile.avatar_key)} ${esc(activeProfile.name)})` : ''}</h3>
      ${renderDetailHouseholdChips(item)}
      <div class="rating-grid">
        <span id="rt-score-display" class="score-display">${scoreVal > 0 ? `★ ${scoreVal.toFixed(1)}` : '— / 10'}</span>
        <input id="rt-slider" class="rating-slider" type="range" min="0" max="10" step="0.5" value="${scoreVal}" />
        <button id="rt-fav" class="pill-btn ${item.rating?.is_favorite ? 'active' : ''}" data-focusable>♥ Favorit</button>
        <button id="rt-master" class="pill-btn ${item.rating?.is_masterpiece ? 'active' : ''}" data-focusable>👑 Meisterwerk</button>
      </div>
      ${coWatchPicker}
      <div class="form-row">
        <input id="rt-notes" class="form-input" placeholder="Eigene Kurznotiz..." value="${esc(item.rating?.notes ?? '')}" />
        <input id="rt-tags" class="form-input" placeholder="Tags (Komma-getrennt, z. B. Rewatch, OmU)" value="${esc(detail.tags.join(', '))}" />
        <button id="rt-save" class="btn-primary" style="height:38px;padding:0 18px;font-size:0.86rem" data-focusable>Bewertung speichern</button>
      </div>
    </div>
  `;
}

function renderDetailHeroHtml(detail: MediaItemDetail, activeProfile: ProfileRecord | null): string {
  const { item } = detail;
  const isSquareDetail = item.kind === 'music' || item.kind === 'audiobook' || item.kind === 'audio';
  const supportsCoverFetch =
    ['movie', 'series', 'anime', 'music', 'book', 'audiobook'].includes(item.kind) &&
    !activeProfile?.is_kids;
  const canClearCw = Boolean(
    item.latest_progress &&
      !item.latest_progress.completed &&
      (item.latest_progress.position_ms > 0 || item.latest_progress.locator),
  );

  const customPlaylists = (state.playlistsData?.own ?? []).filter((p) => !p.playlist.is_watchlist);
  const linkedDuoWlButtons = (activeProfile?.linked_groups ?? [])
    .map((g) => {
      const onDuo = item.linked_group_watchlists.some((b) => b.profile_id === g.id);
      const activeStyle = onDuo
        ? `background:${safeCssColor(g.avatar_color)}44;border-color:${safeCssColor(g.avatar_color)}`
        : '';
      return `<button class="pill-btn ${onDuo ? 'active' : ''}" data-dt-toggle-wl="${esc(g.id)}" style="height:36px;${activeStyle}" data-focusable>${onDuo ? `✓ 👥 ${esc(g.name)} Watchlist` : `+ 👥 ${esc(g.name)} Watchlist`}</button>`;
    })
    .join('');

  const customPlSelectHtml =
    customPlaylists.length > 0
      ? `<select id="dt-add-playlist" class="filter-select" style="height:36px" data-focusable>
           <option value="">+ Zu eigener Liste...</option>
           ${customPlaylists.map((p) => `<option value="${esc(p.playlist.id)}">${esc(p.playlist.name)} (${p.playlist.item_count})</option>`).join('')}
         </select>`
      : '';

  return `
    <div class="detail-hero">
      <button id="dt-close" class="detail-close" data-focusable title="Schließen">✕</button>
      <div class="detail-poster ${isSquareDetail ? 'square' : ''}">
        <div class="poster-fallback" style="--hue-a:${hashHue(item.title)}">
          <span class="poster-fallback-kind">${KIND_LABELS[item.kind]}</span>
          <span class="poster-fallback-title">${esc(item.title)}</span>
        </div>
        <img src="${artworkUrl(item.id, 'poster', item.updated_at, 800)}" decoding="async" alt="${esc(item.title)}" data-img-fallback="remove" />
      </div>
      <div class="detail-info">
        <div class="detail-meta-row">
          <span class="badge badge-kind">${KIND_LABELS[item.kind]}</span>
          ${item.has_online_files ? '<span class="badge badge-online">● Online</span>' : '<span class="badge badge-offline">● Offline-Laufwerk</span>'}
          ${item.release_year ? `<span>${item.release_year}</span>` : ''}
          ${item.artist_or_author ? `<span>${esc(item.artist_or_author)}</span>` : ''}
          ${item.collection_name ? `<span class="badge">${esc(item.collection_name)}</span>` : ''}
          ${item.genres.map((g) => `<span class="badge">${esc(g)}</span>`).join('')}
        </div>
        <h2 class="detail-title">${esc(item.title)}</h2>
        ${item.overview ? `<p style="color:#cbd2e0;font-size:0.92rem;line-height:1.5">${esc(item.overview)}</p>` : ''}
        <div class="hero-actions" style="margin-top:8px">
          ${renderDetailPrimaryAction(detail)}
          <button id="dt-wl-own" class="btn-secondary ${item.in_my_watchlist ? 'active' : ''}" data-focusable title="${item.in_my_watchlist ? 'Von Watchlist entfernen' : 'Zur Watchlist hinzufügen'}">${item.in_my_watchlist ? '✓ Watchlist (✕)' : '★ Watchlist'}</button>
          ${canClearCw ? '<button id="dt-clear-cw" class="btn-secondary" data-focusable title="Aus Weiterschauen entfernen">✕ Aus Weiterschauen</button>' : ''}
          ${supportsCoverFetch ? '<button id="dt-fetch-meta" class="btn-secondary" data-focusable>🎨 Cover</button>' : ''}
          ${(item.kind === 'music' || item.kind === 'audiobook') && !activeProfile?.is_kids ? '<button id="dt-embed-tags" class="btn-secondary" data-focusable>MP3-Tag</button>' : ''}
        </div>
        ${linkedDuoWlButtons || customPlSelectHtml ? `<div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-top:6px">${linkedDuoWlButtons}${customPlSelectHtml}</div>` : ''}
        ${renderDetailKidsApproveHtml(item, activeProfile)}
        ${
          supportsCoverFetch
            ? `<div style="display:flex;gap:8px;margin-top:8px;max-width:460px;width:100%">
                 <input id="dt-custom-query" class="form-input" style="height:34px;font-size:0.82rem;min-width:140px" placeholder="Abweichender Suchbegriff für Cover..." />
                 <button id="dt-fetch-custom" class="pill-btn" data-focusable>Suchen</button>
               </div>`
            : ''
        }
      </div>
    </div>
  `;
}

function mountDetailPhotoAutoScroll(panel: HTMLElement, detail: MediaItemDetail): void {
  if (detail.item.kind !== 'photo' || detail.files.length === 0) return;
  const gridEl = panel.querySelector<HTMLElement>('#dt-photo-grid');
  const sentinelEl = panel.querySelector<HTMLElement>('#dt-photo-sentinel');
  const backdrop = document.getElementById('detail-backdrop')!;
  if (!gridEl || !sentinelEl) return;

  let rendered = 0;
  const CHUNK = 120;
  const appendPhotos = () => {
    if (rendered >= detail.files.length) return;
    const end = Math.min(detail.files.length, rendered + CHUNK);
    const wrap = document.createElement('div');
    let html = '';
    for (let idx = rendered; idx < end; idx++) {
      const f = detail.files[idx];
      const badge = f.companion_preview_path
        ? `${f.extension.toUpperCase()}+JPG`
        : f.extension.toUpperCase();
      html += `
        <button class="photo-tile" data-lb-idx="${idx}" data-focusable title="${esc(f.file_name)}">
          <img src="${previewUrl(f.id, 360)}" loading="lazy" decoding="async" alt="${esc(f.file_name)}" />
          <span class="photo-tile-badge">${esc(badge)}</span>
        </button>
      `;
    }
    wrap.innerHTML = html;
    wrap.querySelectorAll<HTMLButtonElement>('[data-lb-idx]').forEach((btn) => {
      btn.addEventListener('click', () => openLightbox(detail.files, Number(btn.dataset.lbIdx)));
    });
    const frag = document.createDocumentFragment();
    while (wrap.firstChild) frag.appendChild(wrap.firstChild);
    gridEl.appendChild(frag);
    rendered = end;
    if (rendered >= detail.files.length) disconnectPhotoObserver();
  };

  appendPhotos();
  if (detail.files.length > CHUNK) {
    activePhotoObserver = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) appendPhotos();
      },
      { root: backdrop, rootMargin: '900px 0px' },
    );
    activePhotoObserver.observe(sentinelEl);
  }
}

function mountDetailMusicAzRail(
  panel: HTMLElement,
  item: MediaItemSummary,
  musicDisplayFiles: MediaFileRecord[],
): void {
  if (item.kind !== 'music' || state.artistTrackSort !== 'title_asc' || musicDisplayFiles.length < 20) {
    return;
  }
  const flatList = panel.querySelector<HTMLElement>('#dt-flat-track-list');
  const backdrop = document.getElementById('detail-backdrop')!;
  if (!flatList) return;

  const firstIndexByLetter = new Map<string, number>();
  for (let i = 0; i < musicDisplayFiles.length; i++) {
    const meta = parseMusicFileMeta(musicDisplayFiles[i]);
    const b = letterBucket(meta.title || musicDisplayFiles[i].file_name.replace(/\.[^.]+$/, ''));
    if (!firstIndexByLetter.has(b)) firstIndexByLetter.set(b, i);
  }
  if (firstIndexByLetter.size < 2) return;

  activeModalAzRail = mountAzRail({
    firstIndexByLetter,
    totalItems: musicDisplayFiles.length,
    scrollContainer: backdrop,
    host: backdrop,
    extraClass: 'az-rail-modal',
    onJumpToIndex: (idx, instant) => {
      const row = flatList.children[idx] as HTMLElement | undefined;
      row?.scrollIntoView({ behavior: instant ? 'auto' : 'smooth', block: 'start' });
    },
    getCurrentVisibleLetter: () => {
      const rows = flatList.children;
      if (rows.length === 0) return null;
      let lo = 0;
      let hi = rows.length - 1;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if ((rows[mid] as HTMLElement).getBoundingClientRect().bottom < 80) lo = mid + 1;
        else hi = mid;
      }
      const f = musicDisplayFiles[lo];
      if (!f) return null;
      const m = parseMusicFileMeta(f);
      return letterBucket(m.title || f.file_name.replace(/\.[^.]+$/, ''));
    },
  });
}

function wireDetailProfileAndCollectionEvents(panel: HTMLElement, detail: MediaItemDetail): void {
  const { item } = detail;

  panel.querySelectorAll<HTMLButtonElement>('[data-dt-switch-prof]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      setActiveProfileId(btn.dataset.dtSwitchProf!);
      await loadProfilesState();
      await openMediaDetail(item.id);
      void refreshCurrentView();
      showToast('Profil gewechselt — Verlauf & Watchlist aktualisiert');
    });
  });

  panel.querySelector('#dt-open-franchise')?.addEventListener('click', () => {
    if (!item.franchise_key) return;
    state.openDetail = null;
    state.openFranchiseKey = item.franchise_key;
    if (item.franchise_key.startsWith('book-series:')) {
      void openBookGroupModal('series', item.franchise_key.slice('book-series:'.length), getFranchiseCallbacks());
    } else {
      void openFranchiseModal(item.franchise_key, getFranchiseCallbacks());
    }
  });

  panel.querySelector('#dt-wl-own')?.addEventListener('click', async () => {
    const res = await api.toggleWatchlist(item.id);
    showToast(res.in_watchlist ? 'Zur Watchlist hinzugefügt' : 'Von Watchlist entfernt');
    await openMediaDetail(item.id);
    void refreshCurrentView();
  });

  panel.querySelector('#dt-clear-cw')?.addEventListener('click', async () => {
    await api.removeFromContinueWatching(item.id);
    showToast('Aus Weiterschauen entfernt');
    await openMediaDetail(item.id);
    void refreshCurrentView();
  });

  panel.querySelectorAll<HTMLButtonElement>('[data-dt-toggle-wl]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const res = await api.toggleWatchlist(item.id, btn.dataset.dtToggleWl!);
      showToast(res.in_watchlist ? 'Zur gemeinsamen Duo-Watchlist hinzugefügt' : 'Von Duo-Watchlist entfernt');
      await openMediaDetail(item.id);
      void refreshCurrentView();
    });
  });

  panel.querySelector('#dt-add-playlist')?.addEventListener('change', async (e) => {
    const sel = e.target as HTMLSelectElement;
    if (!sel.value) return;
    await api.addPlaylistItem(sel.value, item.id);
    showToast('Zur Liste hinzugefügt');
    sel.value = '';
    void refreshCurrentView();
  });

  panel.querySelectorAll<HTMLButtonElement>('[data-dt-kids-id]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const next = btn.dataset.dtKidsNext!;
      const rule = next === 'allow' ? 'allow' : next === 'block' ? 'block' : null;
      await api.setKidsItemRule(btn.dataset.dtKidsId!, item.id, rule);
      await loadProfilesState();
      const msg =
        rule === 'allow'
          ? 'Für Kinder-Konto freigegeben!'
          : rule === 'block'
            ? 'Für Kinder-Konto gesperrt'
            : 'Kinder-Regel zurückgesetzt';
      showToast(msg);
      renderDetailModal();
    });
  });
}

function wireDetailCoverEvents(panel: HTMLElement, item: MediaItemSummary): void {
  const triggerSingleCoverFetch = async (customQuery?: string) => {
    showToast(customQuery ? `Suche Cover für „${customQuery}“...` : 'Suche Cover & Infos (lokaler SSD-Cache)...');
    const isAudio = item.kind === 'music' || item.kind === 'audiobook';
    const res = await api.fetchSingleMetadata(item.id, {
      custom_query: customQuery || undefined,
      force_online: Boolean(customQuery) || Boolean(item.poster_path),
      embed_in_audio_tags: isAudio && state.embedAudioTagsChecked,
    });
    if (res.updated) {
      const embNote =
        res.embed_summary && res.embed_summary.embedded > 0
          ? ` + in ${res.embed_summary.embedded} Audio-Datei(en) eingebettet!`
          : '';
      showToast(`Cover lokal gecacht (${res.source ?? 'ok'})${embNote}`);
      await openMediaDetail(item.id);
      void refreshCurrentView();
    } else {
      showToast('Kein passender Treffer — probiere ggf. einen eigenen Suchbegriff');
    }
  };

  panel.querySelector('#dt-fetch-meta')?.addEventListener('click', () => void triggerSingleCoverFetch());
  panel.querySelector('#dt-fetch-custom')?.addEventListener('click', () => {
    const q = (panel.querySelector('#dt-custom-query') as HTMLInputElement | null)?.value.trim();
    void triggerSingleCoverFetch(q || undefined);
  });
  panel.querySelector('#dt-embed-tags')?.addEventListener('click', async () => {
    showToast('Bette Cover in MP3/FLAC/M4B-Tags (ID3v2.3) ein...');
    const res = await api.embedItemCover(item.id, false);
    showToast(
      `Tags fertig: ${res.embedded} eingebettet · ${res.skipped} hatten bereits Cover${res.failed > 0 ? ` · ${res.failed} fehlgeschlagen` : ''}`,
    );
  });
}

function wireDetailMusicAndAudioEvents(
  panel: HTMLElement,
  detail: MediaItemDetail,
  activeProfile: ProfileRecord | null,
  musicDisplayFiles: MediaFileRecord[],
  musicGroupStartIndex: Map<string, number>,
): void {
  const { item } = detail;
  const playAudioFromDetail = (startIdx: number, openNowPlaying = false) => {
    const queue = musicDisplayFiles.length > 0 ? musicDisplayFiles : detail.files;
    if (queue.length === 0) return;
    const targetFile = queue[startIdx];
    const curAudio = player.getAudioState();
    if (!openNowPlaying && targetFile && curAudio.active && curAudio.fileId === targetFile.id) {
      player.toggleCurrentAudioPlayPause();
      return;
    }
    void player.playAudioQueue(queue, startIdx, item.title, item.artist_or_author, {
      mediaItemId: item.id,
      itemUpdatedAt: item.updated_at,
      isKidsProfile: Boolean(activeProfile?.is_kids),
      onParentalBlocked: (st) => openParentalLockModal(st, getAccountCallbacks()),
      onOpenArtist: (mid) => void openMediaDetail(mid),
      openNowPlaying,
    });
  };

  panel.querySelector('#dt-play-audio-all')?.addEventListener('click', () => {
    playAudioFromDetail(0, false);
    showToast(`Spiele ${item.title}`);
  });
  panel.querySelector('#dt-music-sort')?.addEventListener('change', (e) => {
    const val = (e.target as HTMLSelectElement).value;
    if (val === 'album' || val === 'genre' || val === 'title_asc' || val === 'year_desc') {
      state.artistTrackSort = val;
      renderDetailModal();
    }
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-artist-genre]').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.artistTrackGenre = btn.dataset.artistGenre || '';
      renderDetailModal();
    });
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-play-group-key]').forEach((btn) => {
    btn.addEventListener('click', () => {
      playAudioFromDetail(musicGroupStartIndex.get(btn.dataset.playGroupKey || '') ?? 0, false);
    });
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-play-track-idx]').forEach((btn) => {
    btn.addEventListener('click', () => playAudioFromDetail(Number(btn.dataset.playTrackIdx), false));
  });

  if (state.artistFocusAlbum) {
    const targetAlbum = state.artistFocusAlbum;
    state.artistFocusAlbum = null;
    const blocks = panel.querySelectorAll<HTMLElement>('[data-album-name]');
    for (let i = 0; i < blocks.length; i++) {
      if (blocks[i].dataset.albumName !== targetAlbum) continue;
      blocks[i].classList.add('focused-album');
      window.setTimeout(() => blocks[i].scrollIntoView({ behavior: 'smooth', block: 'start' }), 40);
      break;
    }
  }
}

function wireDetailPlaybackAndBookEvents(
  panel: HTMLElement,
  detail: MediaItemDetail,
  activeProfile: ProfileRecord | null,
): void {
  const { item } = detail;
  const playDetailVideoFile = (
    fileId: string,
    extra?: { subtitle?: string; nextEpisode?: { fileId: string; title: string; subtitle?: string } | null },
  ): void => {
    void player.playVideo({
      fileId,
      title: item.title,
      subtitle: extra?.subtitle,
      nextEpisode: extra?.nextEpisode,
      isKidsProfile: Boolean(activeProfile?.is_kids),
      onProgressSaved: () => void refreshCurrentView(),
      onParentalBlocked: (st) => openParentalLockModal(st, getAccountCallbacks()),
      onWatchTimerUpdated: () => void refreshKidsTimerPill(),
    });
  };

  panel.querySelector('#dt-open-lb')?.addEventListener('click', () => openLightbox(detail.files, 0));
  panel.querySelector('#dt-read-epub')?.addEventListener('click', () => {
    const f = detail.files[0];
    if (!f) return;
    void launchBookReader({
      fileId: f.id,
      contentHash: f.content_hash,
      title: item.title,
      author: item.artist_or_author,
      fileName: f.file_name,
      initialLocator: item.latest_progress?.locator,
    });
  });
  panel.querySelector('#dt-play-primary')?.addEventListener('click', () => {
    if (detail.seasons.length > 0) {
      const season = detail.seasons[state.selectedSeasonIdx] ?? detail.seasons[0];
      const ep = season.episodes.find((e) => !e.progress?.completed && e.files[0]) ?? season.episodes[0];
      if (ep?.files[0]) playEpisodeFromSeason(detail, state.selectedSeasonIdx, season.episodes.indexOf(ep));
    } else if (detail.files[0]) {
      playDetailVideoFile(detail.files[0].id);
    }
  });
  panel.querySelector('#dt-season-select')?.addEventListener('change', (e) => {
    state.selectedSeasonIdx = Number((e.target as HTMLSelectElement).value) || 0;
    renderDetailModal();
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-play-ep-idx]').forEach((btn) => {
    btn.addEventListener('click', () =>
      playEpisodeFromSeason(detail, state.selectedSeasonIdx, Number(btn.dataset.playEpIdx)),
    );
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-toggle-watched]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      await api.saveProgress(btn.dataset.toggleWatched!, {
        position_ms: 0,
        duration_ms: 0,
        completed: btn.dataset.isWatched !== '1',
        manual_override: true,
      });
      await openMediaDetail(item.id);
      void refreshCurrentView();
    });
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-play-file-id]').forEach((btn) => {
    btn.addEventListener('click', () => playDetailVideoFile(btn.dataset.playFileId!));
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-play-clip-idx]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const idx = Number(btn.dataset.playClipIdx);
      const f = detail.files[idx];
      if (!f) return;
      const nextFile = detail.files[idx + 1];
      playDetailVideoFile(f.id, {
        subtitle: f.file_name.replace(/\.[^.]+$/, ''),
        nextEpisode: nextFile
          ? { fileId: nextFile.id, title: item.title, subtitle: nextFile.file_name.replace(/\.[^.]+$/, '') }
          : null,
      });
    });
  });

  const bkSlider = panel.querySelector('#bk-pct-slider') as HTMLInputElement | null;
  if (bkSlider && detail.files[0]) {
    bkSlider.addEventListener('input', () => {
      panel.querySelector('#bk-pct-val')!.textContent = `${bkSlider.value} %`;
    });
    panel.querySelector('#bk-save-prog')!.addEventListener('click', async () => {
      const pct = Number(bkSlider.value);
      await api.saveProgress(detail.files[0].content_hash, {
        position_ms: 0,
        duration_ms: 0,
        locator: `percent:${pct}`,
        progress_percent: pct,
        completed: pct >= 98,
      });
      showToast('Lesefortschritt gespeichert');
      void refreshCurrentView();
    });
  }
}

function collectMemberRatingBox(panel: HTMLElement, pid: string, notes: string): MemberRatingInput {
  const escPid = CSS.escape(pid);
  const sl = panel.querySelector(`[data-cw-slider="${escPid}"]`) as HTMLInputElement | null;
  const v = sl ? Number(sl.value) : 0;
  return {
    profile_id: pid,
    score_10: v >= 1 ? v : null,
    is_favorite: panel.querySelector(`[data-cw-fav="${escPid}"]`)?.classList.contains('active') ?? false,
    is_masterpiece: panel.querySelector(`[data-cw-master="${escPid}"]`)?.classList.contains('active') ?? false,
    notes: notes || null,
  };
}

async function saveDetailRatingFromPanel(
  panel: HTMLElement,
  item: MediaItemSummary,
  activeProfile: ProfileRecord | null,
  isDuoProfile: boolean,
  isFav: boolean,
  isMaster: boolean,
): Promise<void> {
  const notes = (panel.querySelector('#rt-notes') as HTMLInputElement).value.trim();
  const tags = (panel.querySelector('#rt-tags') as HTMLInputElement).value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);

  if (isDuoProfile && activeProfile) {
    const memberRatings = activeProfile.members.map((m) => collectMemberRatingBox(panel, m.id, notes));
    await api.saveRating(item.id, {
      score_10: null,
      is_favorite: memberRatings.some((r) => r.is_favorite),
      is_masterpiece: memberRatings.some((r) => r.is_masterpiece),
      notes: notes || null,
      tags,
      member_ratings: memberRatings,
    });
    showToast(`Gemeinsame Bewertungen für ${activeProfile.members.map((m) => m.name).join(' & ')} gespeichert!`);
  } else {
    const slider = panel.querySelector('#rt-slider') as HTMLInputElement | null;
    const rawScore = slider ? Number(slider.value) : 0;
    const coWatchIds = Array.from(
      panel.querySelectorAll<HTMLInputElement>('[data-cowatch-toggle]:checked'),
    ).map((el) => el.dataset.cowatchToggle!);
    const memberRatings =
      coWatchIds.length > 0 && activeProfile
        ? [
            {
              profile_id: activeProfile.id,
              score_10: rawScore >= 1 ? rawScore : null,
              is_favorite: isFav,
              is_masterpiece: isMaster,
              notes: notes || null,
            },
            ...coWatchIds.map((pid) => collectMemberRatingBox(panel, pid, notes)),
          ]
        : undefined;
    await api.saveRating(item.id, {
      score_10: rawScore >= 1 ? rawScore : null,
      is_favorite: isFav,
      is_masterpiece: isMaster,
      notes: notes || null,
      tags,
      member_ratings: memberRatings,
    });
    showToast(
      coWatchIds.length > 0
        ? `Bewertungen für alle ${coWatchIds.length + 1} Personen gespeichert!`
        : 'Bewertung gespeichert',
    );
  }

  await openMediaDetail(item.id);
  void refreshCurrentView();
}

function wireDetailRatingAndPrefsEvents(
  panel: HTMLElement,
  item: MediaItemSummary,
  activeProfile: ProfileRecord | null,
  isDuoProfile: boolean,
): void {
  let isFav = item.rating?.is_favorite ?? false;
  let isMaster = item.rating?.is_masterpiece ?? false;
  const slider = panel.querySelector('#rt-slider') as HTMLInputElement | null;
  const scoreDisp = panel.querySelector('#rt-score-display');
  const favBtn = panel.querySelector('#rt-fav');
  const masterBtn = panel.querySelector('#rt-master');

  slider?.addEventListener('input', () => {
    const v = Number(slider.value);
    if (scoreDisp) scoreDisp.textContent = v >= 1 ? `★ ${v.toFixed(1)}` : '— / 10';
  });
  favBtn?.addEventListener('click', () => {
    isFav = !isFav;
    favBtn.classList.toggle('active', isFav);
  });
  masterBtn?.addEventListener('click', () => {
    isMaster = !isMaster;
    masterBtn.classList.toggle('active', isMaster);
  });

  const updateDuoAverageBadge = () => {
    if (!isDuoProfile || !scoreDisp) return;
    const vals: number[] = [];
    panel.querySelectorAll<HTMLInputElement>('[data-cw-slider]').forEach((s) => {
      const v = Number(s.value);
      if (v >= 1) vals.push(v);
    });
    scoreDisp.textContent =
      vals.length > 0
        ? `Ø ★ ${(vals.reduce((a, b) => a + b, 0) / vals.length).toFixed(1)} / 10`
        : 'Noch nicht bewertet';
  };

  panel.querySelectorAll<HTMLInputElement>('[data-cw-slider]').forEach((s) => {
    const escPid = CSS.escape(s.dataset.cwSlider!);
    s.addEventListener('input', () => {
      const v = Number(s.value);
      const disp = panel.querySelector(`[data-cw-val="${escPid}"]`);
      if (disp) disp.textContent = v >= 1 ? `★ ${v.toFixed(1)}` : '— / 10';
      updateDuoAverageBadge();
    });
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-cw-fav], [data-cw-master]').forEach((btn) => {
    btn.addEventListener('click', () => btn.classList.toggle('active'));
  });
  panel.querySelectorAll<HTMLInputElement>('[data-cowatch-toggle]').forEach((chk) => {
    chk.addEventListener('change', () => {
      const box = panel.querySelector(`[data-cw-box="${CSS.escape(chk.dataset.cowatchToggle!)}"]`);
      box?.classList.toggle('hidden', !chk.checked);
      const anyChecked =
        panel.querySelectorAll<HTMLInputElement>('[data-cowatch-toggle]:checked').length > 0;
      panel.querySelector('#rt-cowatch-extra')?.classList.toggle('hidden', !anyChecked);
    });
  });

  panel.querySelector('#rt-save')!.addEventListener('click', () => {
    void saveDetailRatingFromPanel(panel, item, activeProfile, isDuoProfile, isFav, isMaster);
  });

  panel.querySelector('#pref-save')?.addEventListener('click', async () => {
    const audio = (panel.querySelector('#pref-audio') as HTMLSelectElement).value || null;
    const sub = (panel.querySelector('#pref-sub') as HTMLSelectElement).value || null;
    const fmt = (panel.querySelector('#pref-fmt') as HTMLSelectElement).value || null;
    await api.savePreferences(item.id, {
      preferred_audio_lang: audio,
      preferred_audio_title: null,
      preferred_sub_lang: sub,
      preferred_sub_format: fmt,
      subtitles_enabled: sub !== 'off',
    });
    showToast('Sprach- & Untertitelpräferenz gespeichert');
  });
}

function renderDetailModal(): void {
  disconnectPhotoObserver();
  destroyModalAzRail();
  const detail = state.openDetail;
  if (!detail) return;

  const panel = document.getElementById('detail-panel')!;
  const activeProfile = getActiveProfile() ?? null;
  const isDuoProfile = Boolean(activeProfile?.is_group && activeProfile.members.length >= 2);
  const mediaContent = renderDetailMediaContent(detail);

  panel.innerHTML = `
    ${renderDetailHeroHtml(detail, activeProfile)}
    <div class="detail-sections">
      ${renderDetailWatchModeBanner(activeProfile)}
      ${renderDetailFranchiseBanner(detail.item)}
      ${mediaContent.html}
      ${renderDetailRatingPanel(detail, activeProfile, isDuoProfile)}
      ${renderDetailPrefsSection(detail)}
    </div>
  `;

  bindImageFallbacks(panel);
  panel.querySelector('#dt-close')!.addEventListener('click', closeDetail);
  focusFirstInActiveView('#dt-play-primary, #dt-read-epub, #dt-open-lb, #dt-play-audio-all, #dt-wl-own');

  mountDetailPhotoAutoScroll(panel, detail);
  mountDetailMusicAzRail(panel, detail.item, mediaContent.musicDisplayFiles);
  wireDetailProfileAndCollectionEvents(panel, detail);
  wireDetailCoverEvents(panel, detail.item);
  wireDetailMusicAndAudioEvents(
    panel,
    detail,
    activeProfile,
    mediaContent.musicDisplayFiles,
    mediaContent.musicGroupStartIndex,
  );
  wireDetailPlaybackAndBookEvents(panel, detail, activeProfile);
  wireDetailRatingAndPrefsEvents(panel, detail.item, activeProfile, isDuoProfile);
}

function playEpisodeFromSeason(detail: MediaItemDetail, seasonIdx: number, epIdx: number): void {
  const season = detail.seasons[seasonIdx];
  const ep = season?.episodes[epIdx];
  const file = ep?.files[0];
  if (!file) return;

  const nextEp = season.episodes[epIdx + 1];
  const nextEpisode =
    nextEp?.files[0]
      ? {
          fileId: nextEp.files[0].id,
          title: detail.item.title,
          subtitle: `S${String(nextEp.season_number).padStart(2, '0')}E${String(nextEp.episode_number).padStart(2, '0')}${nextEp.title ? ` · ${nextEp.title}` : ''}`,
        }
      : null;

  void player.playVideo({
    fileId: file.id,
    title: detail.item.title,
    subtitle: `S${String(ep.season_number).padStart(2, '0')}E${String(ep.episode_number).padStart(2, '0')}${ep.title ? ` · ${ep.title}` : ''}`,
    isKidsProfile: Boolean(getActiveProfile()?.is_kids),
    nextEpisode,
    onProgressSaved: () => void refreshCurrentView(),
    onParentalBlocked: (st) => openParentalLockModal(st, getAccountCallbacks()),
    onWatchTimerUpdated: () => void refreshKidsTimerPill(),
  });
}

// ============================================================================
// PHOTO LIGHTBOX (CANON R5 RAW + COMPANION JPEG)
// ============================================================================
function openLightbox(files: MediaFileRecord[], startIndex: number): void {
  state.lightboxFiles = files;
  state.lightboxIndex = startIndex;
  document.getElementById('lightbox-overlay')!.classList.remove('hidden');
  renderLightboxImage();
}

function closeLightbox(): void {
  document.getElementById('lightbox-overlay')!.classList.add('hidden');
}

function stepLightbox(delta: number): void {
  if (state.lightboxFiles.length === 0) return;
  state.lightboxIndex =
    (state.lightboxIndex + delta + state.lightboxFiles.length) % state.lightboxFiles.length;
  renderLightboxImage();
}

function renderLightboxImage(): void {
  const f = state.lightboxFiles[state.lightboxIndex];
  if (!f) return;
  document.getElementById('lb-title')!.textContent = `${f.file_name} (${state.lightboxIndex + 1} / ${state.lightboxFiles.length})`;
  document.getElementById('lb-meta')!.textContent = f.companion_preview_path
    ? `Master: ${f.extension.toUpperCase()} (${formatBytes(f.size_bytes)}) · Vorschau: Gepaartes JPEG (kein Duplikat)`
    : `${f.extension.toUpperCase()} (${formatBytes(f.size_bytes)}) · Eingebettete RAW-/Original-Vorschau`;
  (document.getElementById('lb-img') as HTMLImageElement).src = previewUrl(f.id, 1600);
  const dl = document.getElementById('lb-download') as HTMLAnchorElement;
  dl.href = streamUrl(f.id);
  dl.download = f.file_name;

  // Preload adjacent ±1 Lightbox photos silently for instant flicking!
  for (const offset of [-1, 1]) {
    if (state.lightboxFiles.length > 1) {
      const adj =
        state.lightboxFiles[
          (state.lightboxIndex + offset + state.lightboxFiles.length) % state.lightboxFiles.length
        ];
      if (adj) {
        const img = new Image();
        img.src = previewUrl(adj.id, 1600);
      }
    }
  }
}

// ============================================================================
// SOURCES, HDD SCANNER & SERVER PAIRING DASHBOARD
// ============================================================================
function renderScanProgressBanner(): string {
  if (state.scanStatus.length === 0) return '';
  const rows = state.scanStatus
    .map((s) => {
      const pct = s.files_total > 0 ? Math.min(100, Math.round((s.files_processed / s.files_total) * 100)) : 0;
      const phaseLabel = s.phase === 'walking' ? 'Durchsuche Ordner...' : 'Indexiere & Hashe';
      return `
        <div style="display:flex;flex-direction:column;gap:6px">
          <div style="display:flex;justify-content:space-between;font-size:0.86rem">
            <span><b>${esc(s.source_name)}</b> (${phaseLabel})</span>
            <span>${s.files_processed.toLocaleString('de-DE')} / ${s.files_total.toLocaleString('de-DE')} (${pct} %)</span>
          </div>
          <div style="height:6px;background:rgba(255,255,255,0.1);border-radius:99px;overflow:hidden">
            <div style="height:100%;width:${pct}%;background:#38bdf8;transition:width 0.3s"></div>
          </div>
        </div>
      `;
    })
    .join('');
  return `
    <div class="panel-card" style="margin:0 36px 8px;border-color:rgba(56,189,248,0.45)">
      <h3>🔄 Aktive HDD-Scans (speichern laufend in SQLite WAL)</h3>
      ${rows}
    </div>
  `;
}

function renderCoverJobProgressHtml(job: ArtworkJobStatus | null): string {
  if (!job || (!job.running && job.processed <= 0)) return '';
  const pct = job.total > 0 ? Math.min(100, Math.round((job.processed / job.total) * 100)) : 0;
  const currentKindLabel = COVER_KIND_LABELS[job.current_kind ?? ''] ?? job.current_kind;
  return `
    <div style="margin-top:8px;padding:10px 12px;border-radius:8px;background:rgba(245,184,46,0.08);border:1px solid rgba(245,184,46,0.3);display:flex;flex-direction:column;gap:6px">
      <div style="display:flex;justify-content:space-between;font-size:0.84rem;gap:12px;flex-wrap:wrap">
        <span>
          <b>${job.running ? '🎨 Lädt Cover-Arts...' : '✓ Letzter Cover-Art-Lauf abgeschlossen'}</b>
          ${job.current_title ? ` · ${esc(currentKindLabel)}: <i>${esc(job.current_title)}</i>` : ''}
        </span>
        <span>${job.processed.toLocaleString('de-DE')} / ${job.total.toLocaleString('de-DE')} (${pct}%)</span>
      </div>
      <div class="coverage-bar"><div class="coverage-fill ${!job.running ? 'complete' : ''}" style="width:${pct}%"></div></div>
      <div style="font-size:0.78rem;color:#cbd2e0;display:flex;gap:14px;flex-wrap:wrap">
        <span>Aktualisiert: <b>${job.updated.toLocaleString('de-DE')}</b></span>
        <span>Lokal extrahiert: <b>${job.local_extracted.toLocaleString('de-DE')}</b></span>
        <span>Online gecacht: <b>${job.online_fetched.toLocaleString('de-DE')}</b></span>
        <span>In Audio-Tags eingebettet: <b>${job.embedded_audio_files.toLocaleString('de-DE')}</b></span>
        ${job.failed > 0 ? `<span style="color:#fca5a5">Ohne Treffer: ${job.failed}</span>` : ''}
      </div>
    </div>
  `;
}

function renderCoverManagerCard(): string {
  const job = state.artworkJob;
  const coverageTiles = state.artworkCoverage
    .map((c) => {
      const pct = c.total > 0 ? Math.min(100, Math.round((c.with_poster / c.total) * 100)) : 100;
      return `
        <div class="coverage-item">
          <div class="coverage-head">
            <b>${esc(COVER_KIND_LABELS[c.kind] ?? c.kind)}</b>
            <span style="color:#cbd2e0">${c.with_poster.toLocaleString('de-DE')} / ${c.total.toLocaleString('de-DE')} (${pct}%)</span>
          </div>
          <div class="coverage-bar"><div class="coverage-fill ${pct >= 98 ? 'complete' : ''}" style="width:${pct}%"></div></div>
        </div>
      `;
    })
    .join('');

  const coverCheckboxes = ['movie', 'series', 'anime', 'music', 'book', 'audiobook']
    .map(
      (k) => `<label class="check-chip"><input type="checkbox" data-cov-kind="${k}" ${state.selectedCoverKinds.includes(k) ? 'checked' : ''} /><span>${esc(COVER_KIND_LABELS[k])}</span></label>`,
    )
    .join('');

  const actionBtn = job?.running
    ? '<button id="btn-stop-covers" class="btn-danger" style="height:36px;padding:0 16px" data-focusable>⏹ Stoppen</button>'
    : '<button id="btn-run-covers" class="btn-primary" style="height:36px;padding:0 16px;font-size:0.86rem" data-focusable>🎨 Fehlende Cover jetzt laden</button>';

  return `
    <div class="panel-card" style="margin:0 36px 14px">
      <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap">
        <div>
          <h3>🎨 Cover-Art & Audio-Tag-Manager (Serien, Filme, Anime, Musik, Bücher, Hörbücher)</h3>
          <div style="font-size:0.8rem;color:#9aa3b8;margin-top:2px">
            Lokal zuerst (EPUB-Cover, Ordner-Bilder, eingebettete Tags) · fehlende Cover dauerhaft auf SSD gecacht · optional verlustfrei als ID3v2.3/FLAC/M4B eingebettet (Mp3tag-kompatibel)
          </div>
        </div>
        <div style="display:flex;gap:8px;flex-wrap:wrap">${actionBtn}</div>
      </div>
      <div class="coverage-grid">${coverageTiles}</div>
      <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-top:6px">${coverCheckboxes}</div>
      <label class="check-chip" style="width:fit-content;margin-top:4px;border-color:rgba(245,184,46,0.35)">
        <input type="checkbox" id="chk-embed-audio-tags" ${state.embedAudioTagsChecked ? 'checked' : ''} />
        <span>🏷 Gefundene Musik- & Hörbuch-Cover auch direkt in MP3 / FLAC / M4B-Dateien einbetten (ID3v2.3)</span>
      </label>
      ${renderCoverJobProgressHtml(job)}
    </div>
  `;
}

function renderSourcesListCard(): string {
  const sourceRows = state.sources
    .map(
      (s) => `
      <div class="track-row">
        <div class="episode-main">
          <div class="episode-title">${esc(s.name)}</div>
          <div class="episode-sub">
            <span>${esc(s.root_path)}</span>
            <span class="badge">${esc(s.library_type)}</span>
            <span class="badge">${s.is_hdd ? 'HDD Sequenziell' : 'SSD Parallel'}</span>
            ${s.is_online ? '<span class="badge badge-online">● Online</span>' : '<span class="badge badge-offline">● Offline</span>'}
          </div>
        </div>
        <div style="display:flex;gap:8px">
          <button class="pill-btn" data-scan-src="${esc(s.id)}" data-focusable>↻ Scannen</button>
          <button class="btn-danger" data-del-src="${esc(s.id)}" data-focusable>Entfernen</button>
        </div>
      </div>
    `,
    )
    .join('');

  return `
    <div class="panel-card" style="grid-column: span 1">
      <h3>Konfigurierte Laufwerke & Netzwerk-Shares (${state.sources.length})</h3>
      <div class="track-list">${sourceRows || '<div style="color:#a5adbe">Noch keine Quellen angelegt.</div>'}</div>
      <hr style="border:none;border-top:1px solid rgba(255,255,255,0.08);margin:6px 0"/>
      <h4 style="font-size:0.9rem;color:#cbd2e0">Neue Festplatte / Ordner / NAS-Share hinzufügen</h4>
      <div class="form-row">
        <input id="src-name" class="form-input" placeholder="Name (z. B. USB Anime 8TB)" />
        <input id="src-path" class="form-input" placeholder="Pfad (z. B. H:\\Anime oder \\\\NAS\\Media)" />
      </div>
      <div class="form-row">
        <select id="src-type" class="filter-select" data-focusable>
          <option value="mixed">Gemischt (Auto-Erkennung)</option>
          <option value="movie">Filme</option>
          <option value="series">Serien</option>
          <option value="anime">Anime</option>
          <option value="music">Musik</option>
          <option value="music_video">Musikvideos</option>
          <option value="book">Bücher (.epub)</option>
          <option value="audiobook">Hörbücher</option>
          <option value="photo">Fotos (inkl. RAW+JPG & Kamera-Videos)</option>
          <option value="home_video">Eigene Videos (Kamera)</option>
          <option value="audio">Audio (Extrahiert, Aufnahmen, Podcasts)</option>
        </select>
        <select id="src-kind" class="filter-select" data-focusable>
          <option value="local_disk">Lokale Festplatte</option>
          <option value="removable_usb">USB-Festplatte (Offline-tolerant)</option>
          <option value="smb_unc">SMB / UNC Netzwerk-Share</option>
          <option value="nfs">NFS Mount</option>
        </select>
        <select id="src-hdd" class="filter-select" data-focusable>
          <option value="true">HDD (Sequenzielles I/O)</option>
          <option value="false">SSD / NVMe (Parallel)</option>
        </select>
        <button id="src-add-btn" class="btn-primary" style="height:36px;padding:0 16px;font-size:0.86rem" data-focusable>+ Hinzufügen</button>
      </div>
    </div>
  `;
}

function renderServerPairingCard(qrSvg: string): string {
  const info = state.serverInfo;
  const caps = state.capabilities;
  const urlsHtml = (info?.local_urls ?? []).map((u) => `<code style="color:#93c5fd">${esc(u)}</code>`).join('<br/>');
  return `
    <div class="panel-card">
      <h3>Heimnetz-Kopplung (Smart-TV, Smartphone & Tablet)</h3>
      <div style="display:flex;gap:20px;flex-wrap:wrap;align-items:center">
        ${qrSvg ? `<div class="qr-box">${qrSvg}</div>` : ''}
        <div style="flex:1;min-width:220px;display:flex;flex-direction:column;gap:8px;font-size:0.86rem;color:#cbd2e0">
          <div><b>Server:</b> ${esc(info?.server_name)} (v${esc(info?.version)})</div>
          <div><b>mDNS Auto-Discovery:</b> ${info?.mdns_active ? '<span class="badge badge-online">Aktiv (_lhmc._tcp.local.)</span>' : '<span class="badge">Aus</span>'}</div>
          <div><b>LG Smart-TV & LAN URLs:</b><br/>${urlsHtml}</div>
          <div><b>GPU Hardware-Transcode:</b><br/>H.264: <code>${esc(caps?.hardware.preferred_h264_encoder)}</code> · HEVC: <code>${esc(caps?.hardware.preferred_hevc_encoder ?? '—')}</code></div>
          <div style="font-size:0.78rem;color:#7b8499">100 % lokal im eigenen WLAN · Optimiert für LG webOS 4.5+ & webOS 23+, Desktop & Mobile</div>
        </div>
      </div>
    </div>
  `;
}

function wireSourcesDashboardEvents(main: HTMLElement): void {
  document.getElementById('btn-reparse')!.addEventListener('click', async () => {
    showToast('Gruppiere Serien- & Anime-Episoden neu (ohne HDD-Zugriff)...');
    const rep = await api.reparseLibrary();
    showToast(`${rep.files_regrouped} Dateien neu gruppiert, ${rep.orphan_items_removed} Einzel-Duplikate bereinigt (${rep.duration_ms} ms)`);
    await refreshCurrentView();
  });

  const launchCoverJob = async () => {
    const kinds =
      state.selectedCoverKinds.length > 0
        ? state.selectedCoverKinds
        : ['audiobook', 'series', 'anime', 'movie', 'music', 'book'];
    const st = await api.startMetadataBatch({
      kinds,
      limit: 20000,
      force_online: false,
      embed_in_audio_tags: state.embedAudioTagsChecked,
    });
    state.artworkJob = st;
    showToast(
      st.total > 0
        ? `Cover-Art-Lauf gestartet für ${st.total.toLocaleString('de-DE')} Titel...`
        : 'Alle ausgewählten Kategorien haben bereits Cover-Arts!',
    );
    await renderSourcesDashboard();
  };

  document.getElementById('btn-fetch-posters')!.addEventListener('click', () => void launchCoverJob());
  document.getElementById('btn-run-covers')?.addEventListener('click', () => void launchCoverJob());
  document.getElementById('btn-stop-covers')?.addEventListener('click', async () => {
    await api.stopMetadataJob();
    showToast('Cover-Art-Lauf wird sauber gestoppt...');
    await refreshCurrentView();
  });

  main.querySelectorAll<HTMLInputElement>('[data-cov-kind]').forEach((chk) => {
    chk.addEventListener('change', () => {
      const k = chk.dataset.covKind!;
      if (chk.checked) {
        if (!state.selectedCoverKinds.includes(k)) state.selectedCoverKinds.push(k);
      } else {
        state.selectedCoverKinds = state.selectedCoverKinds.filter((x) => x !== k);
      }
    });
  });

  document.getElementById('chk-embed-audio-tags')?.addEventListener('change', (e) => {
    state.embedAudioTagsChecked = (e.target as HTMLInputElement).checked;
  });
  document.getElementById('btn-scan-all')!.addEventListener('click', async () => {
    showToast('Scan aller Laufwerke gestartet...');
    await api.scanAll();
    showToast('Scan abgeschlossen');
    await refreshCurrentView();
  });
  main.querySelectorAll<HTMLButtonElement>('[data-scan-src]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      showToast('Laufwerks-Scan gestartet...');
      await api.scanSource(btn.dataset.scanSrc!);
      showToast('Scan abgeschlossen');
      await refreshCurrentView();
    });
  });
  main.querySelectorAll<HTMLButtonElement>('[data-del-src]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      await api.deleteSource(btn.dataset.delSrc!);
      showToast('Quelle entfernt');
      await refreshCurrentView();
    });
  });

  document.getElementById('src-add-btn')!.addEventListener('click', async () => {
    const name = (document.getElementById('src-name') as HTMLInputElement).value.trim();
    const root_path = (document.getElementById('src-path') as HTMLInputElement).value.trim();
    if (!name || !root_path) {
      showToast('Bitte Name und Pfad angeben');
      return;
    }
    await api.createSource(
      {
        name,
        root_path,
        library_type: (document.getElementById('src-type') as HTMLSelectElement).value,
        source_kind: (document.getElementById('src-kind') as HTMLSelectElement).value,
        is_hdd: (document.getElementById('src-hdd') as HTMLSelectElement).value === 'true',
        watch_enabled: true,
      },
      true,
    );
    showToast(`Quelle „${name}“ hinzugefügt & gescannt`);
    await refreshCurrentView();
  });
}

async function renderSourcesDashboard(): Promise<void> {
  const main = document.getElementById('main-content')!;
  const stats = state.stats;
  let qrSvg = '';
  if (state.serverInfo?.pairing_uri) {
    const { default: qrcode } = await import('qrcode-generator');
    const qr = qrcode(0, 'M');
    qr.addData(state.serverInfo.pairing_uri);
    qr.make();
    qrSvg = qr.createSvgTag(4, 0);
  }

  const statsStripHtml = stats
    ? `
      <div class="stats-strip">
        <div class="stat-tile"><div class="stat-value">${stats.total_items.toLocaleString('de-DE')}</div><div class="stat-label">Katalog-Einträge</div></div>
        <div class="stat-tile"><div class="stat-value">${stats.total_files.toLocaleString('de-DE')}</div><div class="stat-label">Indexierte Dateien</div></div>
        <div class="stat-tile"><div class="stat-value">${formatBytes(stats.total_size_bytes)}</div><div class="stat-label">Gesamtgröße</div></div>
        <div class="stat-tile"><div class="stat-value">${stats.raw_jpeg_paired_count.toLocaleString('de-DE')}</div><div class="stat-label">RAW+JPG Paare (dedup)</div></div>
        <div class="stat-tile"><div class="stat-value">${stats.offline_files.toLocaleString('de-DE')}</div><div class="stat-label">Offline-Dateien</div></div>
      </div>
    `
    : '';

  main.innerHTML = `
    <div class="filter-bar">
      <div class="filter-left"><h1 class="view-heading">Laufwerke, Speicherquellen & Heimserver</h1></div>
      <div class="filter-controls">
        <button id="btn-reparse" class="btn-secondary" style="height:38px" data-focusable>🗂 Episoden neu gruppieren</button>
        <button id="btn-fetch-posters" class="btn-secondary" style="height:38px" data-focusable>🎨 Alle Cover laden</button>
        <button id="btn-scan-all" class="btn-primary" style="height:38px" data-focusable>↻ Alle Laufwerke scannen</button>
      </div>
    </div>
    ${statsStripHtml}
    ${renderScanProgressBanner()}
    ${renderCoverManagerCard()}
    <div class="dashboard-grid">
      ${renderSourcesListCard()}
      ${renderServerPairingCard(qrSvg)}
    </div>
  `;

  wireSourcesDashboardEvents(main);
}

// ============================================================================
// BOOTSTRAP (ADAPTIVE POLLING — PAUSES WHEN TAB HIDDEN, 15s IDLE / 3.5s ACTIVE)
// ============================================================================
mountShell();
let statusPollTimer: number | null = null;

function scheduleStatusPoll(): void {
  if (statusPollTimer != null) clearTimeout(statusPollTimer);
  const isBusy = state.scanStatus.length > 0 || Boolean(state.artworkJob?.running);
  const delayMs = isBusy ? 3500 : 15000;
  statusPollTimer = window.setTimeout(async () => {
    if (!document.hidden && !player.isVideoOpen()) {
      await pollLiveScanStatus();
    }
    scheduleStatusPoll();
  }, delayMs);
}

document.addEventListener('visibilitychange', () => {
  if (!document.hidden && !player.isVideoOpen()) {
    void pollLiveScanStatus();
  }
});

void (async () => {
  await loadProfilesState();
  const activeId = getActiveProfileId();
  const hasValidProfile =
    hasSelectedProfileOnDevice() && state.profiles.some((p) => p.id === activeId);
  if (!hasValidProfile && state.profiles.length > 0) {
    await openProfileGate(getAccountCallbacks());
    await loadProfilesState();
  }
  await refreshCurrentView();
  await pollLiveScanStatus();
  scheduleStatusPoll();
})();
