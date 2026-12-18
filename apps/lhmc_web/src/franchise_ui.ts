import { api, artworkUrl, streamUrl } from './api';
import type { UniversalPlayerController } from './player';
import { focusFirstInActiveView } from './spatial';
import type {
  BookGroupDetail,
  EpisodeDetail,
  FranchiseDetail,
  KidsParentalStatus,
  MediaItemDetail,
  MediaItemSummary,
  MediaKind,
  ProfilePlaylistsResponse,
  ProfileRecord,
} from './types';
import { bindImageFallbacks, esc, formatBytes, hashHue, safeCssColor } from './utils';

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

export interface FranchiseUiCallbacks {
  player: UniversalPlayerController;
  getProfiles: () => ProfileRecord[];
  getActiveProfile: () => ProfileRecord | undefined;
  openMediaDetail: (mediaId: string) => Promise<void>;
  openBookReader: (opts: {
    fileId: string;
    contentHash: string;
    title: string;
    author?: string | null;
    fileName?: string | null;
    initialLocator?: string | null;
  }) => Promise<void>;
  closeDetail: () => void;
  refreshCurrentView: () => Promise<void>;
  showToast: (msg: string) => void;
  onParentalBlocked: (status: KidsParentalStatus) => void;
  onWatchTimerUpdated: () => void;
}

export async function openFranchiseModal(
  franchiseKey: string,
  cb: FranchiseUiCallbacks,
): Promise<void> {
  try {
    const detail = await api.getFranchiseDetail(franchiseKey);
    let selectedPartIdx = 0;
    let selectedSeasonIdx = 0;
    // Smart default: jump to first part that is currently in-progress if any!
    const inProgIdx = detail.parts.findIndex(
      (p) => p.item.latest_progress && !p.item.latest_progress.completed && p.item.latest_progress.position_ms > 0,
    );
    if (inProgIdx >= 0) selectedPartIdx = inProgIdx;

    renderFranchiseDetail(detail, selectedPartIdx, selectedSeasonIdx, cb, (newPart, newSeason) => {
      selectedPartIdx = newPart;
      selectedSeasonIdx = newSeason;
    });
    document.getElementById('detail-backdrop')!.classList.remove('hidden');
  } catch (err) {
    cb.showToast(`Reihe konnte nicht geladen werden: ${(err as Error).message}`);
  }
}

function cleanFranchisePartTitle(raw: string): string {
  return raw.replace(/^\d+\s*[-.)]\s*/, '').trim() || raw;
}

export function renderEpisodeRowHtml(
  ep: EpisodeDetail,
  opts: { playAttr: string; idx: number; detailedMeta?: boolean; showWatchedToggle?: boolean },
): string {
  const f = ep.files[0];
  const subPart = opts.detailedMeta && ep.episode_sub_number != null ? `.${ep.episode_sub_number}` : '';
  const endPart =
    opts.detailedMeta && ep.episode_end_number != null
      ? `-E${String(ep.episode_end_number).padStart(2, '0')}`
      : '';
  const code = ep.special_tag
    ? `${ep.special_tag} ${ep.episode_number}`
    : `E${String(ep.episode_number).padStart(2, '0')}${subPart}${endPart}`;
  const watched = ep.progress?.completed ?? false;
  const pct =
    ep.progress && ep.progress.duration_ms > 0
      ? Math.min(100, Math.round((ep.progress.position_ms / ep.progress.duration_ms) * 100))
      : 0;
  const subCount = opts.detailedMeta ? f?.external_subtitles.length ?? 0 : 0;
  const statusTag = watched
    ? '<span style="color:#86efac">✓ Gesehen</span>'
    : pct > 0
      ? `<span style="color:#f5b82e">${pct} %</span>`
      : '';
  const watchedBtn =
    opts.showWatchedToggle && f
      ? `<button class="pill-btn" data-toggle-watched="${esc(f.content_hash)}" data-is-watched="${watched ? '1' : '0'}" data-focusable>${watched ? 'Ungesehen' : '✓ Gesehen'}</button>`
      : '';
  const playAction =
    f && f.availability === 'online'
      ? `<button class="btn-primary" style="height:34px;padding:0 14px;font-size:0.84rem" ${opts.playAttr}="${opts.idx}" data-focusable>▶ Play</button>`
      : '<span class="badge badge-offline">Offline</span>';

  return `
    <div class="episode-row">
      <div class="episode-main">
        <div class="episode-title">${esc(code)}${ep.title ? ` · ${esc(ep.title)}` : ''}</div>
        <div class="episode-sub">
          ${f?.resolution_label ? `<span>${esc(f.resolution_label)}</span>` : ''}
          ${f?.video_codec_hint ? `<span>${esc(f.video_codec_hint.toUpperCase())}</span>` : ''}
          ${opts.detailedMeta && f?.release_group ? `<span>[${esc(f.release_group)}]</span>` : ''}
          ${subCount > 0 ? `<span>💬 ${subCount} Sidecar-Sub</span>` : ''}
          ${f ? `<span>${formatBytes(f.size_bytes)}</span>` : ''}
          ${statusTag}
        </div>
      </div>
      <div style="display:flex;gap:8px;align-items:center">
        ${watchedBtn}
        ${playAction}
      </div>
    </div>
  `;
}

function renderFranchiseSeasonsCard(part: MediaItemDetail, selectedSeasonIdx: number): string {
  const season = part.seasons[selectedSeasonIdx] ?? part.seasons[0];
  const seasonOpts = part.seasons
    .map(
      (s, sIdx) =>
        `<option value="${sIdx}" ${sIdx === selectedSeasonIdx ? 'selected' : ''}>${esc(s.title || `Staffel ${s.season_number}`)} (${s.episodes.length} Ep.)</option>`,
    )
    .join('');
  const epRows = season.episodes
    .map((ep, eIdx) => renderEpisodeRowHtml(ep, { playAttr: 'data-fr-play-ep', idx: eIdx }))
    .join('');

  return `
    <div class="panel-card">
      <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap">
        <div>
          <h3>${esc(part.item.title)}</h3>
          <div style="font-size:0.8rem;color:#a5adbe">${part.seasons.length} Staffel(n) · ${part.item.episode_count} Episoden</div>
        </div>
        <div style="display:flex;gap:8px;align-items:center;flex-wrap:wrap">
          <select id="fr-season-select" class="filter-select" data-focusable>${seasonOpts}</select>
          <button id="fr-open-part-detail" class="pill-btn" data-focusable>★ Bewerten & Details</button>
        </div>
      </div>
      <div class="episode-list">${epRows}</div>
    </div>
  `;
}

function renderFranchiseMovieCard(
  part: MediaItemDetail,
  selectedPartIdx: number,
  totalParts: number,
): string {
  const f = part.files[0];
  const score = part.item.rating?.score_10
    ? `<span class="badge badge-gold">★ ${part.item.rating.score_10.toFixed(1)} / 10</span>`
    : '';
  const duoBadges = part.item.linked_group_watchlists
    .map((b) => `<span class="badge badge-duo">👥 ${esc(b.profile_name)}</span>`)
    .join('');

  return `
    <div class="panel-card">
      <div style="display:flex;gap:18px;align-items:flex-start;flex-wrap:wrap">
        <div class="detail-poster" style="width:118px">
          <div class="poster-fallback" style="--hue-a:${hashHue(part.item.title)}">
            <span class="poster-fallback-kind">${KIND_LABELS[part.item.kind]}</span>
            <span class="poster-fallback-title">${esc(part.item.title)}</span>
          </div>
          <img src="${artworkUrl(part.item.id, 'poster', part.item.updated_at, 360)}" decoding="async" alt="${esc(part.item.title)}" data-img-fallback="remove" />
        </div>
        <div style="flex:1;min-width:220px;display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;gap:6px;flex-wrap:wrap;align-items:center">
            <span class="badge badge-kind">Teil ${selectedPartIdx + 1} / ${totalParts}</span>
            ${part.item.release_year ? `<span class="badge">${part.item.release_year}</span>` : ''}
            ${score}
            ${part.item.in_my_watchlist ? '<span class="badge badge-watchlist">★ Meine Watchlist</span>' : ''}
            ${duoBadges}
          </div>
          <h3 style="font-size:1.2rem">${esc(part.item.title)}</h3>
          ${part.item.overview ? `<p style="font-size:0.88rem;color:#cbd2e0;line-height:1.5">${esc(part.item.overview)}</p>` : ''}
          ${
            f
              ? `<div class="episode-sub"><span>${esc(f.extension.toUpperCase())}</span>${f.resolution_label ? `<span>${esc(f.resolution_label)}</span>` : ''}<span>${formatBytes(f.size_bytes)}</span></div>`
              : ''
          }
          <div style="display:flex;gap:8px;flex-wrap:wrap;margin-top:4px">
            ${f && f.availability === 'online' ? `<button id="fr-play-movie" class="btn-primary" style="height:38px" data-focusable>▶ Film starten</button>` : '<span class="badge badge-offline">Offline</span>'}
            <button id="fr-toggle-wl" class="btn-secondary" style="height:38px" data-focusable>${part.item.in_my_watchlist ? '✓ Auf meiner Watchlist' : '★ Auf meine Watchlist'}</button>
            <button id="fr-open-part-detail" class="pill-btn" style="height:38px" data-focusable>ℹ Details & Co-Watch Bewertung</button>
          </div>
        </div>
      </div>
    </div>
  `;
}

function renderFranchisePartsChecklist(parts: MediaItemDetail[], selectedPartIdx: number): string {
  return parts
    .map((p, idx) => {
      const done = p.item.latest_progress?.completed ?? false;
      const pct =
        p.item.latest_progress && !done && p.item.latest_progress.duration_ms > 0
          ? Math.round((p.item.latest_progress.position_ms / p.item.latest_progress.duration_ms) * 100)
          : 0;
      const activeRow = idx === selectedPartIdx ? 'border-color:var(--accent);background:rgba(229,9,20,0.08)' : '';
      return `
        <button class="track-row" style="width:100%;text-align:left;${activeRow}" data-fr-jump="${idx}" data-focusable>
          <div class="episode-main">
            <div class="episode-title">${idx + 1}. ${esc(p.item.title)}</div>
            <div class="episode-sub">
              <span>${KIND_LABELS[p.item.kind]}</span>
              ${p.item.release_year ? `<span>${p.item.release_year}</span>` : ''}
              ${p.item.episode_count > 0 ? `<span>${p.item.episode_count} Ep.</span>` : ''}
              ${p.item.rating?.score_10 ? `<span style="color:#f5b82e">★ ${p.item.rating.score_10.toFixed(1)}</span>` : ''}
              ${done ? '<span style="color:#86efac">✓ Gesehen</span>' : pct > 0 ? `<span style="color:#f5b82e">${pct} %</span>` : ''}
            </div>
          </div>
          <span class="pill-btn" style="height:28px;font-size:0.75rem">${idx === selectedPartIdx ? 'Ausgewählt' : 'Öffnen'}</span>
        </button>
      `;
    })
    .join('');
}

function playFranchiseSeasonEpisode(
  part: MediaItemDetail,
  seasonIdx: number,
  epIdx: number,
  isKidsProfile: boolean,
  cb: FranchiseUiCallbacks,
): void {
  const season = part.seasons[seasonIdx] ?? part.seasons[0];
  const ep = season?.episodes[epIdx];
  const f = ep?.files[0];
  if (!f) return;
  const nextEp = season.episodes[epIdx + 1];
  void cb.player.playVideo({
    fileId: f.id,
    title: part.item.title,
    subtitle: `S${String(ep.season_number).padStart(2, '0')}E${String(ep.episode_number).padStart(2, '0')}`,
    isKidsProfile,
    nextEpisode: nextEp?.files[0]
      ? {
          fileId: nextEp.files[0].id,
          title: part.item.title,
          subtitle: `S${String(nextEp.season_number).padStart(2, '0')}E${String(nextEp.episode_number).padStart(2, '0')}`,
        }
      : null,
    onProgressSaved: () => void cb.refreshCurrentView(),
    onParentalBlocked: cb.onParentalBlocked,
    onWatchTimerUpdated: cb.onWatchTimerUpdated,
  });
}

function wireFranchiseDetailEvents(
  panel: HTMLElement,
  fr: FranchiseDetail,
  part: MediaItemDetail,
  selectedPartIdx: number,
  selectedSeasonIdx: number,
  isKidsProfile: boolean,
  cb: FranchiseUiCallbacks,
  rerender: (partIdx: number, seasonIdx?: number) => void,
): void {
  panel.querySelector('#fr-close')!.addEventListener('click', cb.closeDetail);
  focusFirstInActiveView('#fr-play-current, #fr-play-movie, #fr-close');

  panel.querySelector('#fr-part-select')!.addEventListener('change', (e) => {
    rerender(Number((e.target as HTMLSelectElement).value) || 0, 0);
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-fr-tab]').forEach((btn) => {
    btn.addEventListener('click', () => rerender(Number(btn.dataset.frTab || 0), 0));
  });
  panel.querySelectorAll<HTMLButtonElement>('[data-fr-jump]').forEach((btn) => {
    btn.addEventListener('click', () => rerender(Number(btn.dataset.frJump || 0), 0));
  });
  panel.querySelector('#fr-season-select')?.addEventListener('change', (e) => {
    rerender(selectedPartIdx, Number((e.target as HTMLSelectElement).value) || 0);
  });

  const playCurrentPart = () => {
    if (part.seasons.length > 0) {
      const season = part.seasons[selectedSeasonIdx] ?? part.seasons[0];
      const ep = season.episodes.find((e) => !e.progress?.completed && e.files[0]) ?? season.episodes[0];
      if (!ep) return;
      playFranchiseSeasonEpisode(part, selectedSeasonIdx, season.episodes.indexOf(ep), isKidsProfile, cb);
    } else if (part.files[0]) {
      const nextPart = fr.parts[selectedPartIdx + 1];
      const nextMovieFile = nextPart && nextPart.seasons.length === 0 ? nextPart.files[0] : null;
      void cb.player.playVideo({
        fileId: part.files[0].id,
        title: part.item.title,
        isKidsProfile,
        nextEpisode: nextMovieFile ? { fileId: nextMovieFile.id, title: nextPart.item.title } : null,
        onProgressSaved: () => void cb.refreshCurrentView(),
        onParentalBlocked: cb.onParentalBlocked,
        onWatchTimerUpdated: cb.onWatchTimerUpdated,
      });
    }
  };

  panel.querySelector('#fr-play-current')?.addEventListener('click', playCurrentPart);
  panel.querySelector('#fr-play-movie')?.addEventListener('click', playCurrentPart);

  panel.querySelectorAll<HTMLButtonElement>('[data-fr-play-ep]').forEach((btn) => {
    btn.addEventListener('click', () => {
      playFranchiseSeasonEpisode(part, selectedSeasonIdx, Number(btn.dataset.frPlayEp || 0), isKidsProfile, cb);
    });
  });

  panel.querySelector('#fr-open-part-detail')?.addEventListener('click', () => {
    void cb.openMediaDetail(part.item.id);
  });

  panel.querySelector('#fr-toggle-wl')?.addEventListener('click', async () => {
    const res = await api.toggleWatchlist(part.item.id);
    part.item.in_my_watchlist = res.in_watchlist;
    cb.showToast(res.in_watchlist ? 'Zur Watchlist hinzugefügt' : 'Von Watchlist entfernt');
    rerender(selectedPartIdx, selectedSeasonIdx);
    void cb.refreshCurrentView();
  });

  panel.querySelectorAll<HTMLButtonElement>('[data-fr-kids-bulk]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const kpid = btn.dataset.frKidsBulk!;
      const allow = btn.dataset.frKidsAllow === '1';
      const ids = fr.parts.map((p) => p.item.id);
      await api.setKidsItemRulesBulk(kpid, ids, allow ? 'allow' : null);
      cb.showToast(
        allow
          ? `Alle ${ids.length} Teile von „${fr.title}“ für Kinder freigegeben!`
          : `Freigabe für „${fr.title}“ entfernt`,
      );
      await cb.refreshCurrentView();
      await openFranchiseModal(fr.key, cb);
    });
  });
}

function renderFranchiseDetail(
  fr: FranchiseDetail,
  selectedPartIdx: number,
  selectedSeasonIdx: number,
  cb: FranchiseUiCallbacks,
  onSelectChange: (partIdx: number, seasonIdx: number) => void,
): void {
  const panel = document.getElementById('detail-panel')!;
  const part: MediaItemDetail | undefined = fr.parts[selectedPartIdx] ?? fr.parts[0];
  if (!part) return;

  const activeProfile = cb.getActiveProfile();
  const kidsProfiles = cb.getProfiles().filter((p) => p.is_kids);
  const totalEpisodes = fr.parts.reduce((acc, p) => acc + p.item.episode_count, 0);
  const kindSummary = fr.kinds.map((k) => KIND_LABELS[k] ?? k).join(' + ');

  const partOptions = fr.parts
    .map((p, idx) => {
      const cleanT = cleanFranchisePartTitle(p.item.title);
      const tag =
        p.seasons.length > 0
          ? `${KIND_LABELS[p.item.kind]} · ${p.item.episode_count} Ep.`
          : `${KIND_LABELS[p.item.kind]}${p.item.release_year ? ` (${p.item.release_year})` : ''}`;
      return `<option value="${idx}" ${idx === selectedPartIdx ? 'selected' : ''}>${idx + 1}. ${esc(cleanT)} — ${esc(tag)}</option>`;
    })
    .join('');

  const quickTabs = fr.parts
    .map((p, idx) => {
      const cleanT = cleanFranchisePartTitle(p.item.title);
      const shortLabel = cleanT.length > 26 ? `${cleanT.slice(0, 24)}…` : cleanT;
      return `<button class="pill-btn ${idx === selectedPartIdx ? 'active' : ''}" data-fr-tab="${idx}" data-focusable>${idx + 1}. ${esc(shortLabel)}</button>`;
    })
    .join('');

  const partContentHtml =
    part.seasons.length > 0
      ? renderFranchiseSeasonsCard(part, selectedSeasonIdx)
      : renderFranchiseMovieCard(part, selectedPartIdx, fr.parts.length);

  const kidsBulkButtons =
    !activeProfile?.is_kids && kidsProfiles.length > 0
      ? kidsProfiles
          .map((kp) => {
            const allAllowed = fr.parts.every((p) =>
              kp.kids_settings?.allowed_item_ids.includes(p.item.id),
            );
            return `<button class="btn-secondary" style="height:38px;border-color:rgba(74,222,128,0.5)" data-fr-kids-bulk="${esc(kp.id)}" data-fr-kids-allow="${allAllowed ? '0' : '1'}" data-focusable>
              ${allAllowed ? `✓ Reihe für ${esc(kp.name)} freigegeben` : `🧒 Ganze Reihe für ${esc(kp.name)} freigeben`}
            </button>`;
          })
          .join('')
      : '';

  panel.innerHTML = `
    <div class="detail-hero">
      <button id="fr-close" class="detail-close" data-focusable title="Schließen">✕</button>
      <div class="detail-poster">
        <div class="poster-fallback" style="--hue-a:${hashHue(fr.title)}">
          <span class="poster-fallback-kind">Reihe · ${fr.parts.length} Teile</span>
          <span class="poster-fallback-title">${esc(fr.title)}</span>
        </div>
        <img src="${artworkUrl(fr.poster_media_id, 'poster', fr.poster_updated_at, 800)}" decoding="async" alt="${esc(fr.title)}" data-img-fallback="remove" />
      </div>
      <div class="detail-info">
        <div class="detail-meta-row">
          <span class="badge badge-franchise">📚 Reihe / Franchise</span>
          <span class="badge">${fr.parts.length} Teile</span>
          <span class="badge">${esc(kindSummary)}</span>
          ${totalEpisodes > 0 ? `<span class="badge">${totalEpisodes} Episoden gesamt</span>` : ''}
        </div>
        <h2 class="detail-title">${esc(fr.title)}</h2>
        <div style="font-size:0.86rem;color:#a5adbe">
          Alle Filme, Serien & Staffeln dieser Reihe in richtiger Reihenfolge gebündelt.
        </div>
        <div class="hero-actions" style="margin-top:8px">
          <button id="fr-play-current" class="btn-primary" data-focusable>▶ Teil ${selectedPartIdx + 1} starten</button>
          ${kidsBulkButtons}
        </div>
      </div>
    </div>

    <div class="detail-sections">
      <div class="panel-card">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap">
          <h3>Teil / Staffel auswählen (Watch-Order)</h3>
          <select id="fr-part-select" class="filter-select" style="max-width:100%;min-width:240px" data-focusable>${partOptions}</select>
        </div>
        <div class="franchise-part-tabs">${quickTabs}</div>
      </div>

      ${partContentHtml}

      <div class="panel-card">
        <h3>Alle Teile der Reihe „${esc(fr.title)}“ (${fr.parts.length})</h3>
        <div class="track-list">${renderFranchisePartsChecklist(fr.parts, selectedPartIdx)}</div>
      </div>
    </div>
  `;

  bindImageFallbacks(panel);
  const rerender = (pIdx: number, sIdx = 0) => {
    onSelectChange(pIdx, sIdx);
    renderFranchiseDetail(fr, pIdx, sIdx, cb, onSelectChange);
  };
  wireFranchiseDetailEvents(
    panel,
    fr,
    part,
    selectedPartIdx,
    selectedSeasonIdx,
    Boolean(activeProfile?.is_kids),
    cb,
    rerender,
  );
}

// ============================================================================
// BOOK SERIES / AUTHOR GROUP MODAL (SEAMLESS INFINITE SCROLL FOR ALL VOLUMES)
// ============================================================================
export async function openBookGroupModal(
  mode: 'series' | 'author' | string,
  groupKey: string,
  cb: FranchiseUiCallbacks,
): Promise<void> {
  let currentQuery = '';
  let searchTimer: number | null = null;
  let activeObserver: IntersectionObserver | null = null;

  const loadAndRender = async () => {
    try {
      if (activeObserver) {
        activeObserver.disconnect();
        activeObserver = null;
      }
      const detail = await api.getBookGroupDetail(mode, groupKey, {
        q: currentQuery || undefined,
        limit: 10000,
        offset: 0,
      });
      activeObserver = renderBookGroupModal(detail, currentQuery, cb, {
        onQueryChange: (q) => {
          currentQuery = q;
          if (searchTimer != null) clearTimeout(searchTimer);
          searchTimer = window.setTimeout(() => void loadAndRender(), 220);
        },
        onReload: () => void loadAndRender(),
      });
      document.getElementById('detail-backdrop')!.classList.remove('hidden');
    } catch (err) {
      cb.showToast(`Buchreihe konnte nicht geladen werden: ${(err as Error).message}`);
    }
  };

  await loadAndRender();
}

function renderBookGroupRow(part: BookGroupDetail['books'][number], idx: number): string {
  const it = part.item;
  const numBadge =
    part.book_number != null
      ? `<span class="badge badge-franchise" style="min-width:62px;justify-content:center">Band ${part.book_number}</span>`
      : `<span class="badge" style="min-width:44px;justify-content:center">#${idx + 1}</span>`;
  const pct = Math.round(it.latest_progress?.progress_percent ?? 0);
  const done = it.latest_progress?.completed ?? false;
  const score = it.rating?.score_10
    ? `<span style="color:#f5b82e">★ ${it.rating.score_10.toFixed(1)}</span>`
    : '';
  const duoTags = it.linked_group_watchlists
    .map((b) => `<span class="badge badge-duo">👥 ${esc(b.profile_name)}</span>`)
    .join('');

  let fileActions = '';
  if (it.primary_file_id && it.has_online_files) {
    const dlName = esc(part.primary_file_name || `${it.title}.epub`);
    if ((part.file_extension ?? '').toLowerCase() === 'epub') {
      fileActions = `<button class="btn-primary" style="height:34px;padding:0 12px;font-size:0.82rem" data-bg-read-idx="${idx}" data-focusable>📖 Lesen</button>
                     <a class="pill-btn" style="height:34px;padding:0 10px;font-size:0.78rem;text-decoration:none" href="${streamUrl(it.primary_file_id)}" target="_blank" rel="noopener noreferrer" download="${dlName}" title="Herunterladen" data-focusable>⬇</a>`;
    } else {
      fileActions = `<a class="btn-primary" style="height:34px;padding:0 12px;font-size:0.82rem;text-decoration:none" href="${streamUrl(it.primary_file_id)}" target="_blank" rel="noopener noreferrer" download="${dlName}" data-focusable>⬇ Laden</a>`;
    }
  }

  return `
    <div class="episode-row" data-bg-idx="${idx}">
      <div style="display:flex;align-items:center;gap:12px;flex:1;min-width:0">
        ${numBadge}
        <div class="episode-main">
          <div class="episode-title">${esc(it.title)}</div>
          <div class="episode-sub">
            ${it.artist_or_author ? `<span>${esc(it.artist_or_author)}</span>` : ''}
            ${part.file_extension ? `<span>.${esc(part.file_extension.toUpperCase())}</span>` : ''}
            ${part.file_size_bytes > 0 ? `<span>${formatBytes(part.file_size_bytes)}</span>` : ''}
            ${score}
            ${it.in_my_watchlist ? '<span style="color:#93c5fd">★ Watchlist</span>' : ''}
            ${duoTags}
            ${done ? '<span style="color:#86efac">✓ Gelesen</span>' : pct > 0 ? `<span style="color:#f5b82e">${pct} %</span>` : ''}
          </div>
        </div>
      </div>
      <div style="display:flex;gap:8px;align-items:center;flex-shrink:0">
        ${fileActions}
        <button class="pill-btn" data-bg-open-book="${esc(it.id)}" data-focusable>ℹ Details</button>
      </div>
    </div>
  `;
}

function renderBookGroupHeroMarkup(bg: BookGroupDetail, cb: FranchiseUiCallbacks, unitLabel: string): string {
  const activeProfile = cb.getActiveProfile();
  const kidsProfiles = cb.getProfiles().filter((p) => p.is_kids);
  const isAuthor = bg.mode === 'author';
  const kidsBulkButtons =
    !activeProfile?.is_kids && kidsProfiles.length > 0
      ? kidsProfiles
          .map((kp) => {
            const allAllowed =
              bg.all_item_ids.length > 0 &&
              bg.all_item_ids.every((id) => kp.kids_settings?.allowed_item_ids.includes(id));
            return `<button class="btn-secondary" style="height:38px;border-color:rgba(74,222,128,0.5)" data-bg-kids-bulk="${esc(kp.id)}" data-bg-kids-allow="${allAllowed ? '0' : '1'}" data-focusable>
              ${allAllowed ? `✓ Alle ${bg.total_books} ${unitLabel} für ${esc(kp.name)} freigegeben` : `🧒 Ganze Reihe für ${esc(kp.name)} freigeben`}
            </button>`;
          })
          .join('')
      : '';

  return `
    <div class="detail-hero">
      <button id="bg-close" class="detail-close" data-focusable title="Schließen">✕</button>
      <div class="detail-poster">
        <div class="poster-fallback" style="--hue-a:${hashHue(bg.title)}">
          <span class="poster-fallback-kind">${isAuthor ? 'Autor' : 'Buchreihe'} · ${bg.total_books} ${unitLabel}</span>
          <span class="poster-fallback-title">${esc(bg.title)}</span>
        </div>
        <img src="${artworkUrl(bg.poster_media_id, 'poster', bg.poster_updated_at, 800)}" decoding="async" alt="${esc(bg.title)}" data-img-fallback="remove" />
      </div>
      <div class="detail-info">
        <div class="detail-meta-row">
          <span class="badge badge-franchise">${isAuthor ? '✍ Autor-Sammlung' : '📚 Buchreihe'}</span>
          <span class="badge">${bg.total_books.toLocaleString('de-DE')} ${unitLabel}</span>
          ${bg.author_hint && !isAuthor ? `<span class="badge">${esc(bg.author_hint)}</span>` : ''}
        </div>
        <h2 class="detail-title">${esc(bg.title)}</h2>
        <div style="font-size:0.86rem;color:#a5adbe">
          Alle ${bg.total_books.toLocaleString('de-DE')} ${unitLabel} durchgehend nach Lesereihenfolge sortiert — einfach scrollen oder direkt nach Band filtern.
        </div>
        ${kidsBulkButtons ? `<div class="hero-actions" style="margin-top:8px">${kidsBulkButtons}</div>` : ''}
      </div>
    </div>
  `;
}

function mountBookGroupChunkedList(
  panel: HTMLElement,
  backdrop: HTMLElement,
  bg: BookGroupDetail,
  cb: FranchiseUiCallbacks,
): IntersectionObserver | null {
  const listEl = panel.querySelector('#bg-book-list')!;
  const sentinelEl = panel.querySelector('#bg-sentinel')!;
  let rendered = 0;
  const CHUNK = 120;

  const appendMore = () => {
    if (rendered >= bg.books.length) return;
    const end = Math.min(bg.books.length, rendered + CHUNK);
    const wrap = document.createElement('div');
    let html = '';
    for (let i = rendered; i < end; i++) html += renderBookGroupRow(bg.books[i], i);
    wrap.innerHTML = html;
    wrap.querySelectorAll<HTMLButtonElement>('[data-bg-open-book]').forEach((btn) => {
      btn.addEventListener('click', () => void cb.openMediaDetail(btn.dataset.bgOpenBook!));
    });
    wrap.querySelectorAll<HTMLButtonElement>('[data-bg-read-idx]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const part = bg.books[Number(btn.dataset.bgReadIdx || 0)];
        if (!part?.item.primary_file_id) return;
        const det = await api.getMediaDetail(part.item.id).catch(() => null);
        const f = det?.files[0];
        await cb.openBookReader({
          fileId: part.item.primary_file_id,
          contentHash: f?.content_hash ?? part.item.latest_progress?.content_hash ?? '',
          title: part.item.title,
          author: part.item.artist_or_author,
          fileName: part.primary_file_name,
          initialLocator: det?.item.latest_progress?.locator ?? part.item.latest_progress?.locator,
        });
      });
    });
    while (wrap.firstChild) listEl.appendChild(wrap.firstChild);
    rendered = end;
  };

  bindImageFallbacks(panel);
  appendMore();
  if (bg.books.length <= CHUNK) return null;

  const observer = new IntersectionObserver(
    (entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      bindImageFallbacks(panel);
      appendMore();
      if (rendered >= bg.books.length) observer.disconnect();
    },
    { root: backdrop, rootMargin: '800px 0px' },
  );
  observer.observe(sentinelEl);
  return observer;
}

function renderBookGroupModal(
  bg: BookGroupDetail,
  query: string,
  cb: FranchiseUiCallbacks,
  nav: { onQueryChange: (q: string) => void; onReload: () => void },
): IntersectionObserver | null {
  const panel = document.getElementById('detail-panel')!;
  const backdrop = document.getElementById('detail-backdrop')!;
  const unitLabel = bg.mode === 'author' ? 'Bücher' : 'Bände';

  panel.innerHTML = `
    ${renderBookGroupHeroMarkup(bg, cb, unitLabel)}
    <div class="detail-sections">
      <div class="panel-card">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
          <h3>Alle ${bg.filtered_books.toLocaleString('de-DE')} ${unitLabel} in Lesereihenfolge</h3>
          <input id="bg-search" class="form-input" style="height:36px;max-width:280px" placeholder="Band-Nr. oder Titel filtern..." value="${esc(query)}" />
        </div>
        <div id="bg-book-list" class="episode-list">
          ${bg.books.length === 0 ? '<div class="empty-state" style="padding:24px">Keine Bände für diesen Suchfilter gefunden.</div>' : ''}
        </div>
        <div id="bg-sentinel" class="scroll-sentinel"></div>
      </div>
    </div>
  `;

  const observer = mountBookGroupChunkedList(panel, backdrop, bg, cb);

  panel.querySelector('#bg-close')!.addEventListener('click', () => {
    observer?.disconnect();
    cb.closeDetail();
  });
  focusFirstInActiveView('[data-bg-read], #bg-close');

  const searchInp = panel.querySelector('#bg-search') as HTMLInputElement;
  if (query) {
    searchInp.focus();
    searchInp.setSelectionRange(query.length, query.length);
  }
  searchInp.addEventListener('input', () => nav.onQueryChange(searchInp.value.trim()));

  panel.querySelectorAll<HTMLButtonElement>('[data-bg-kids-bulk]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const allow = btn.dataset.bgKidsAllow === '1';
      await api.setKidsItemRulesBulk(btn.dataset.bgKidsBulk!, bg.all_item_ids, allow ? 'allow' : null);
      cb.showToast(
        allow
          ? `Alle ${bg.all_item_ids.length} ${unitLabel} von „${bg.title}“ für Kinder freigegeben!`
          : `Freigabe für „${bg.title}“ entfernt`,
      );
      await cb.refreshCurrentView();
      nav.onReload();
    });
  });

  return observer;
}

function renderPlaylistsSection(
  playlists: ProfilePlaylistsResponse['own'],
  isLinkedGroup: boolean,
  renderMediaCard: (item: MediaItemSummary, shape: 'poster' | 'square' | 'photo') => string,
): string {
  if (playlists.length === 0) return '';
  return playlists
    .map((pl) => {
      const cards =
        pl.items.length > 0
          ? `<div class="media-grid" style="padding:12px 0 4px">
              ${pl.items
                .map(
                  (it) => `
                <div style="position:relative;display:flex;flex-direction:column;gap:6px">
                  ${renderMediaCard(it, it.kind === 'music' || it.kind === 'audiobook' ? 'square' : 'poster')}
                  ${!isLinkedGroup ? `<button class="pill-btn" style="height:28px;font-size:0.74rem;justify-content:center" data-rm-pl="${esc(pl.playlist.id)}" data-rm-media="${esc(it.id)}">✕ Entfernen</button>` : ''}
                </div>
              `,
                )
                .join('')}
            </div>`
          : '<div style="font-size:0.86rem;color:#7b8499;padding:8px 0">Noch keine Einträge in dieser Liste.</div>';

      const actionBtn = isLinkedGroup
        ? `<button class="pill-btn" data-pl-switch="${esc(pl.playlist.profile_id)}">Zu ${esc(pl.playlist.profile_name)} wechseln</button>`
        : !pl.playlist.is_watchlist
          ? `<button class="btn-danger" data-del-pl="${esc(pl.playlist.id)}">Liste löschen</button>`
          : '';

      return `
        <div class="panel-card" style="${isLinkedGroup ? 'border-color:rgba(192,132,252,0.45)' : ''}">
          <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
            <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap">
              <span class="profile-avatar-sm" style="background:${safeCssColor(pl.playlist.avatar_color)}">${esc(pl.playlist.avatar_key)}</span>
              <h3>${esc(pl.playlist.name)}</h3>
              <span class="shelf-count">${pl.items.length}</span>
              ${isLinkedGroup ? `<span class="badge badge-duo">👥 Gemeinsame Liste von ${esc(pl.playlist.profile_name)} · Verlauf getrennt</span>` : ''}
            </div>
            <div style="display:flex;gap:8px;align-items:center">${actionBtn}</div>
          </div>
          ${cards}
        </div>
      `;
    })
    .join('');
}

export function renderPlaylistsTab(
  container: HTMLElement,
  data: ProfilePlaylistsResponse,
  activeProfile: ProfileRecord | undefined,
  renderMediaCard: (item: MediaItemSummary, shape: 'poster' | 'square' | 'photo') => string,
  opts: {
    onOpenMedia: (id: string) => void;
    onSwitchProfile: (profileId: string) => Promise<void>;
    onReload: () => Promise<void>;
    showToast: (msg: string) => void;
  },
): void {
  container.innerHTML = `
    <div class="filter-bar">
      <div class="filter-left">
        <h1 class="view-heading">★ Watchlists & Eigene Listen</h1>
        ${activeProfile ? `<span class="badge" style="background:${safeCssColor(activeProfile.avatar_color)};border-color:transparent">${esc(activeProfile.avatar_key)} ${esc(activeProfile.name)}</span>` : ''}
      </div>
      <div class="filter-controls">
        <input id="new-pl-name" class="form-input" style="height:36px;min-width:200px" placeholder="Neue Playlist (z. B. Filmabend)..." />
        <button id="new-pl-btn" class="btn-primary" style="height:36px;padding:0 16px;font-size:0.86rem" data-focusable>+ Liste anlegen</button>
      </div>
    </div>

    <div style="padding:12px 36px 36px;display:flex;flex-direction:column;gap:20px" class="playlists-wrap">
      ${renderPlaylistsSection(data.own, false, renderMediaCard)}
      ${
        data.linked_groups.length > 0
          ? `<div class="profile-section-title" style="margin-top:8px">👥 Verbundene Gemeinsame Listen (immer im Blick!)</div>
             ${renderPlaylistsSection(data.linked_groups, true, renderMediaCard)}`
          : ''
      }
    </div>
  `;

  bindImageFallbacks(container);
  container.querySelectorAll<HTMLElement>('[data-media-id]').forEach((el) => {
    el.addEventListener('click', () => {
      if (el.dataset.mediaId) opts.onOpenMedia(el.dataset.mediaId);
    });
  });
  container.querySelector('#new-pl-btn')!.addEventListener('click', async () => {
    const name = (container.querySelector('#new-pl-name') as HTMLInputElement).value.trim();
    if (!name) return;
    await api.createPlaylist(name);
    opts.showToast(`Liste „${name}“ erstellt`);
    await opts.onReload();
  });
  container.querySelectorAll<HTMLButtonElement>('[data-del-pl]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      await api.deletePlaylist(btn.dataset.delPl!);
      opts.showToast('Liste gelöscht');
      await opts.onReload();
    });
  });
  container.querySelectorAll<HTMLButtonElement>('[data-rm-pl]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      await api.removePlaylistItem(btn.dataset.rmPl!, btn.dataset.rmMedia!);
      opts.showToast('Aus Liste entfernt');
      await opts.onReload();
    });
  });
  container.querySelectorAll<HTMLButtonElement>('[data-pl-switch]').forEach((btn) => {
    btn.addEventListener('click', () => void opts.onSwitchProfile(btn.dataset.plSwitch!));
  });
}
