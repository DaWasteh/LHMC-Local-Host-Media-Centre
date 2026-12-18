import { api, streamUrl } from './api';
import type { EpubReaderManifest } from './types';
import { esc } from './utils';

export interface OpenEpubReaderOptions {
  fileId: string;
  contentHash: string;
  title: string;
  author?: string | null;
  fileName?: string | null;
  initialLocator?: string | null;
  onProgressSaved?: () => void;
  showToast?: (msg: string) => void;
}

type ReaderTheme = 'paper' | 'night' | 'slate' | 'oled';
type ReaderFont = 'serif' | 'sans';

interface ReaderPrefs {
  theme: ReaderTheme;
  fontSize: number;
  font: ReaderFont;
}

const PREFS_KEY = 'lhmc_epub_reader_prefs_v2';
const LEGACY_PREFS_KEY = 'lhmc_epub_reader_prefs';

function normalizeTheme(val: unknown): ReaderTheme {
  if (val === 'paper' || val === 'night' || val === 'slate' || val === 'oled') return val;
  // Migrate legacy harsh themes (`sepia` / `light`) onto warm matte `paper` beige
  return 'paper';
}

function loadPrefs(): ReaderPrefs {
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    if (raw) {
      const p = JSON.parse(raw) as Partial<ReaderPrefs>;
      return {
        theme: normalizeTheme(p.theme),
        fontSize: typeof p.fontSize === 'number' ? Math.min(28, Math.max(14, p.fontSize)) : 19,
        font: p.font === 'sans' ? 'sans' : 'serif',
      };
    }
    // Carry over font preferences from v1 while upgrading default theme to eye-friendly warm paper beige
    const legacy = localStorage.getItem(LEGACY_PREFS_KEY);
    if (legacy) {
      const p = JSON.parse(legacy) as { fontSize?: number; font?: string };
      return {
        theme: 'paper',
        fontSize: typeof p.fontSize === 'number' ? Math.min(28, Math.max(14, p.fontSize)) : 19,
        font: p.font === 'sans' ? 'sans' : 'serif',
      };
    }
  } catch {
    // ignore storage errors
  }
  return { theme: 'paper', fontSize: 19, font: 'serif' };
}

function savePrefs(prefs: ReaderPrefs): void {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
  }
}

function parseLocator(
  locator: string | null | undefined,
  manifest: EpubReaderManifest,
): { chapter: number; scrollPct: number } {
  const chapterCount = manifest.chapter_count;
  if (!locator || chapterCount <= 0) return { chapter: 0, scrollPct: 0 };
  const m = locator.match(/^ch:(\d+)(?::(\d+))?/);
  if (m) {
    const ch = Math.max(0, Math.min(chapterCount - 1, Number(m[1]) || 0));
    const sp = Math.max(0, Math.min(100, Number(m[2]) || 0));
    return { chapter: ch, scrollPct: sp };
  }
  const pm = locator.match(/^percent:(\d+)/);
  if (pm && chapterCount > 0) {
    const pct = Math.max(0, Math.min(100, Number(pm[1]) || 0));
    const totalChars = manifest.total_text_chars ?? 0;
    if (totalChars > 0 && manifest.chapters.length === chapterCount) {
      const target = (pct / 100) * totalChars;
      let acc = 0;
      for (let i = 0; i < chapterCount; i++) {
        const chChars = manifest.chapters[i]?.text_chars ?? 0;
        if (acc + chChars >= target || i === chapterCount - 1) {
          const into = chChars > 0 ? Math.min(100, Math.max(0, Math.round(((target - acc) / chChars) * 100))) : 0;
          return { chapter: i, scrollPct: into };
        }
        acc += chChars;
      }
    }
    return { chapter: Math.min(chapterCount - 1, Math.floor((pct / 100) * chapterCount)), scrollPct: 0 };
  }
  return { chapter: 0, scrollPct: 0 };
}

let activeOverlay: HTMLElement | null = null;

export function isEpubReaderOpen(): boolean {
  return activeOverlay !== null;
}

export function closeEpubReader(): void {
  const closeBtn = activeOverlay?.querySelector<HTMLButtonElement>('#er-close');
  if (closeBtn) {
    closeBtn.click();
  } else if (activeOverlay) {
    activeOverlay.remove();
    activeOverlay = null;
    document.body.classList.remove('reader-open');
  }
}

/**
 * Integrated OLED / Sepia / Light In-Browser EPUB Reader (code-split lazy chunk!).
 * Streams individual sanitized chapters from `/api/v1/books/{file_id}/manifest` & `/chapter/{idx}`
 * and auto-syncs per-profile cross-device reading position (`ch:<idx>:<scrollPct>`).
 */
export async function openEpubReader(opts: OpenEpubReaderOptions): Promise<void> {
  if (activeOverlay) {
    closeEpubReader();
  }

  const prefs = loadPrefs();
  let manifest: EpubReaderManifest | null = null;
  let currentChapter = 0;
  let scrollSaveTimer: number | null = null;
  let lastSavedLocator = '';

  const overlay = document.createElement('div');
  overlay.id = 'epub-reader-overlay';
  overlay.className = `epub-reader theme-${prefs.theme} font-${prefs.font}`;
  overlay.innerHTML = `
    <header class="er-topbar">
      <div class="er-top-left">
        <button id="er-close" class="er-btn" data-focusable title="Schließen (Esc)">← Zurück</button>
        <button id="er-toc-btn" class="er-btn" data-focusable title="Inhaltsverzeichnis">☰ Kapitel</button>
        <div class="er-title-wrap">
          <div id="er-book-title" class="er-book-title">${esc(opts.title)}</div>
          <div id="er-chapter-sub" class="er-chapter-sub">${esc(opts.author || 'Lade E-Book...')}</div>
        </div>
      </div>
      <div class="er-top-right">
        <div class="er-theme-group" role="group" aria-label="Augenschonendes Farbschema">
          <button class="er-theme-chip ${prefs.theme === 'paper' ? 'active' : ''}" data-er-theme="paper" data-focusable title="Warmes Buchpapier (Beige, blendfrei)"><span class="er-swatch" style="background:#ebe2cd;border-color:#9e8f75"></span>Papier</button>
          <button class="er-theme-chip ${prefs.theme === 'night' ? 'active' : ''}" data-er-theme="night" data-focusable title="Warm-Dunkel (Beige auf Anthrazit, ideal abends)"><span class="er-swatch" style="background:#211e1a;border-color:#d4c8b2"></span>Nacht</button>
          <button class="er-theme-chip ${prefs.theme === 'slate' ? 'active' : ''}" data-er-theme="slate" data-focusable title="Weiches Dunkelgrau"><span class="er-swatch" style="background:#1b1f27;border-color:#8a93a6"></span>Dunkel</button>
          <button class="er-theme-chip ${prefs.theme === 'oled' ? 'active' : ''}" data-er-theme="oled" data-focusable title="OLED Schwarz mit gedämpfter Schrift"><span class="er-swatch" style="background:#000000;border-color:#bdb7aa"></span>OLED</button>
        </div>
        <button id="er-font-dec" class="er-btn er-btn-compact" data-focusable title="Schrift kleiner">A−</button>
        <button id="er-font-inc" class="er-btn er-btn-compact" data-focusable title="Schrift größer">A+</button>
        <button id="er-font-fam" class="er-btn er-btn-compact" data-focusable title="Schriftart wechseln">${prefs.font === 'serif' ? 'Serif' : 'Sans'}</button>
        <a class="er-btn er-btn-dl" data-focusable href="${streamUrl(opts.fileId)}" target="_blank" rel="noopener noreferrer" download="${esc(opts.fileName || `${opts.title}.epub`)}" title="Original .EPUB herunterladen">⬇<span class="er-dl-label"> .EPUB</span></a>
      </div>
    </header>

    <div class="er-body-shell">
      <aside id="er-toc-drawer" class="er-toc-drawer hidden">
        <div class="er-toc-header">
          <strong>Inhaltsverzeichnis</strong>
          <button id="er-toc-close" class="er-btn er-btn-compact">✕</button>
        </div>
        <div id="er-toc-list" class="er-toc-list"></div>
      </aside>

      <div id="er-scroll" class="er-scroll">
        <article id="er-content" class="er-content" style="font-size:${prefs.fontSize}px">
          <div class="er-loading">
            <div class="vp-spinner"></div>
            <div>Öffne E-Book...</div>
          </div>
        </article>
        <div class="er-chapter-end-nav">
          <button id="er-end-prev" class="er-nav-pill">‹ Vorheriges Kapitel</button>
          <button id="er-end-next" class="er-nav-pill primary">Nächstes Kapitel ›</button>
        </div>
      </div>
    </div>

    <footer class="er-footer">
      <button id="er-prev" class="er-btn">‹ Zurück</button>
      <div class="er-progress-wrap">
        <div id="er-progress-label" class="er-progress-label">Lade...</div>
        <div class="er-progress-track"><div id="er-progress-fill" class="er-progress-fill" style="width:0%"></div></div>
      </div>
      <button id="er-next" class="er-btn">Weiter ›</button>
    </footer>
  `;

  document.body.appendChild(overlay);
  document.body.classList.add('reader-open');
  activeOverlay = overlay;

  const scrollEl = overlay.querySelector<HTMLElement>('#er-scroll')!;
  const contentEl = overlay.querySelector<HTMLElement>('#er-content')!;
  const chapterSubEl = overlay.querySelector<HTMLElement>('#er-chapter-sub')!;
  const tocDrawerEl = overlay.querySelector<HTMLElement>('#er-toc-drawer')!;
  const tocListEl = overlay.querySelector<HTMLElement>('#er-toc-list')!;
  const progLabelEl = overlay.querySelector<HTMLElement>('#er-progress-label')!;
  const progFillEl = overlay.querySelector<HTMLElement>('#er-progress-fill')!;
  const prevBtn = overlay.querySelector<HTMLButtonElement>('#er-prev')!;
  const nextBtn = overlay.querySelector<HTMLButtonElement>('#er-next')!;
  const endPrevBtn = overlay.querySelector<HTMLButtonElement>('#er-end-prev')!;
  const endNextBtn = overlay.querySelector<HTMLButtonElement>('#er-end-next')!;

  const computeScrollPct = (): number => {
    const scrollable = scrollEl.scrollHeight - scrollEl.clientHeight;
    if (scrollable <= 8) return 0;
    return Math.min(100, Math.max(0, Math.round((scrollEl.scrollTop / scrollable) * 100)));
  };

  const computeBookPct = (): number => {
    if (!manifest || manifest.chapter_count <= 0) return 0;
    const scrollable = scrollEl.scrollHeight - scrollEl.clientHeight;
    const chScroll =
      scrollable <= 8
        ? currentChapter >= manifest.chapter_count - 1
          ? 1
          : 0
        : Math.min(1, Math.max(0, scrollEl.scrollTop / scrollable));

    const totalChars = manifest.total_text_chars ?? 0;
    if (totalChars > 0 && manifest.chapters.length === manifest.chapter_count) {
      let charsBefore = 0;
      for (let i = 0; i < currentChapter; i++) {
        charsBefore += manifest.chapters[i]?.text_chars ?? 0;
      }
      const curChars = manifest.chapters[currentChapter]?.text_chars ?? 0;
      const readChars = charsBefore + chScroll * curChars;
      const raw = (readChars / totalChars) * 100;
      // If standing at the very top of a prose chapter preceded only by tiny cover/title pages (< 1.5%), show 0% until scrolling begins
      if (chScroll === 0 && raw < 1.5) return 0;
      return Math.min(100, Math.max(0, Math.round(raw)));
    }

    // Fallback for image-only EPUBs (0 text characters across all spine entries)
    const raw = ((currentChapter + chScroll) / manifest.chapter_count) * 100;
    return Math.min(100, Math.max(0, Math.round(raw)));
  };

  const updateProgressBar = (): void => {
    if (!manifest) return;
    const pct = computeBookPct();
    progLabelEl.textContent = `Kapitel ${currentChapter + 1} / ${manifest.chapter_count} · ${pct} %`;
    progFillEl.style.width = `${pct}%`;
    const atFirst = currentChapter <= 0;
    const atLast = currentChapter >= manifest.chapter_count - 1;
    prevBtn.disabled = atFirst;
    endPrevBtn.disabled = atFirst;
    nextBtn.disabled = atLast;
    endNextBtn.disabled = atLast;
  };

  const persistProgress = async (notifyUi = false): Promise<void> => {
    if (!manifest || !opts.contentHash) return;
    const scrollPct = computeScrollPct();
    const bookPct = computeBookPct();
    // Don't pollute "Weiterschauen" when user merely peeks at the cover (0%) without turning a page or scrolling
    if (!opts.initialLocator && currentChapter === 0 && scrollPct === 0 && bookPct === 0) {
      return;
    }
    const locator = `ch:${currentChapter}:${scrollPct}`;
    if (!notifyUi && locator === lastSavedLocator) return;
    lastSavedLocator = locator;
    const isCompleted =
      bookPct >= 97 ||
      (currentChapter >= manifest.chapter_count - 1 && scrollPct >= 92 && bookPct >= 85);
    try {
      await api.saveProgress(opts.contentHash, {
        position_ms: 0,
        duration_ms: 0,
        locator,
        progress_percent: bookPct,
        completed: isCompleted,
      });
      if (notifyUi) opts.onProgressSaved?.();
    } catch {
      // ignore transient save error during reading
    }
  };

  const renderToc = (): void => {
    if (!manifest) return;
    tocListEl.innerHTML = manifest.chapters
      .map(
        (ch) => `
        <button class="er-toc-item ${ch.index === currentChapter ? 'active' : ''}" data-er-ch="${ch.index}">
          <span class="er-toc-num">${ch.index + 1}</span>
          <span class="er-toc-text">${esc(ch.title)}</span>
        </button>
      `,
      )
      .join('');
    tocListEl.querySelectorAll<HTMLButtonElement>('[data-er-ch]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const idx = Number(btn.dataset.erCh || 0);
        tocDrawerEl.classList.add('hidden');
        void loadChapter(idx, 0);
      });
    });
  };

  const loadChapter = async (idx: number, restoreScrollPct = 0): Promise<void> => {
    if (!manifest) return;
    const clamped = Math.max(0, Math.min(manifest.chapter_count - 1, idx));
    currentChapter = clamped;
    contentEl.innerHTML = `<div class="er-loading"><div class="vp-spinner"></div><div>Lade Kapitel ${clamped + 1}...</div></div>`;
    renderToc();
    updateProgressBar();

    try {
      const ch = await api.getBookChapter(opts.fileId, clamped);
      chapterSubEl.textContent = `${ch.title}${opts.author ? ` · ${opts.author}` : ''}`;
      // Server-side strictly sanitized HTML (zero scripts/events/styles; assets rewritten to /api/v1/books/{id}/asset/...)
      contentEl.innerHTML = ch.html.trim()
        ? ch.html
        : `<p style="opacity:0.7;text-align:center;margin:48px 0">Leerer Abschnitt (Kapitel ${clamped + 1})</p>`;

      // Wire internal chapter links cleanly
      contentEl.querySelectorAll<HTMLAnchorElement>('a[data-epub-chapter]').forEach((a) => {
        a.addEventListener('click', (e) => {
          e.preventDefault();
          const targetIdx = Number(a.dataset.epubChapter);
          if (!Number.isNaN(targetIdx)) void loadChapter(targetIdx, 0);
        });
      });

      // Restore scroll offset (or top of chapter)
      requestAnimationFrame(() => {
        if (restoreScrollPct > 0) {
          const maxScroll = Math.max(0, scrollEl.scrollHeight - scrollEl.clientHeight);
          scrollEl.scrollTop = Math.round((restoreScrollPct / 100) * maxScroll);
        } else {
          scrollEl.scrollTop = 0;
        }
        updateProgressBar();
        void persistProgress(false);
      });
    } catch (err) {
      contentEl.innerHTML = `<div class="er-loading"><div>Kapitel konnte nicht geladen werden: ${esc((err as Error).message)}</div></div>`;
    }
  };

  // Controls
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      void handleClose();
    } else if (e.key === 'ArrowRight' || e.key === 'PageDown') {
      if (scrollEl.scrollTop + scrollEl.clientHeight >= scrollEl.scrollHeight - 24) {
        if (manifest && currentChapter < manifest.chapter_count - 1) {
          e.preventDefault();
          void loadChapter(currentChapter + 1, 0);
        }
      }
    } else if (e.key === 'ArrowLeft' || e.key === 'PageUp') {
      if (scrollEl.scrollTop <= 8 && currentChapter > 0) {
        e.preventDefault();
        void loadChapter(currentChapter - 1, 0);
      }
    }
  };

  const handleClose = async () => {
    if (scrollSaveTimer != null) clearTimeout(scrollSaveTimer);
    window.removeEventListener('keydown', onKeyDown);
    await persistProgress(true);
    overlay.remove();
    activeOverlay = null;
    document.body.classList.remove('reader-open');
  };

  overlay.querySelector('#er-close')!.addEventListener('click', () => void handleClose());
  overlay.querySelector('#er-toc-btn')!.addEventListener('click', () => {
    tocDrawerEl.classList.toggle('hidden');
  });
  overlay.querySelector('#er-toc-close')!.addEventListener('click', () => {
    tocDrawerEl.classList.add('hidden');
  });

  prevBtn.addEventListener('click', () => void loadChapter(currentChapter - 1, 0));
  nextBtn.addEventListener('click', () => void loadChapter(currentChapter + 1, 0));
  endPrevBtn.addEventListener('click', () => void loadChapter(currentChapter - 1, 0));
  endNextBtn.addEventListener('click', () => void loadChapter(currentChapter + 1, 0));

  overlay.querySelectorAll<HTMLButtonElement>('[data-er-theme]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const nextTheme = btn.dataset.erTheme as ReaderTheme;
      prefs.theme = nextTheme;
      savePrefs(prefs);
      overlay.classList.remove('theme-paper', 'theme-night', 'theme-slate', 'theme-oled');
      overlay.classList.add(`theme-${nextTheme}`);
      overlay.querySelectorAll('.er-theme-chip').forEach((c) => c.classList.remove('active'));
      btn.classList.add('active');
    });
  });

  const applyFont = () => {
    contentEl.style.fontSize = `${prefs.fontSize}px`;
    overlay.classList.remove('font-serif', 'font-sans');
    overlay.classList.add(`font-${prefs.font}`);
    overlay.querySelector('#er-font-fam')!.textContent = prefs.font === 'serif' ? 'Serif' : 'Sans';
    savePrefs(prefs);
  };

  overlay.querySelector('#er-font-dec')!.addEventListener('click', () => {
    prefs.fontSize = Math.max(14, prefs.fontSize - 2);
    applyFont();
  });
  overlay.querySelector('#er-font-inc')!.addEventListener('click', () => {
    prefs.fontSize = Math.min(28, prefs.fontSize + 2);
    applyFont();
  });
  overlay.querySelector('#er-font-fam')!.addEventListener('click', () => {
    prefs.font = prefs.font === 'serif' ? 'sans' : 'serif';
    applyFont();
  });

  scrollEl.addEventListener('scroll', () => {
    updateProgressBar();
    if (scrollSaveTimer != null) clearTimeout(scrollSaveTimer);
    scrollSaveTimer = window.setTimeout(() => void persistProgress(false), 1800);
  });

  // Mobile horizontal swipe between chapters
  let touchStartX = 0;
  let touchStartY = 0;
  scrollEl.addEventListener(
    'touchstart',
    (e) => {
      if (e.touches.length === 1) {
        touchStartX = e.touches[0].clientX;
        touchStartY = e.touches[0].clientY;
      }
    },
    { passive: true },
  );
  scrollEl.addEventListener(
    'touchend',
    (e) => {
      if (e.changedTouches.length !== 1 || !manifest) return;
      const dx = e.changedTouches[0].clientX - touchStartX;
      const dy = Math.abs(e.changedTouches[0].clientY - touchStartY);
      if (Math.abs(dx) > 80 && dy < 55) {
        if (dx < 0 && currentChapter < manifest.chapter_count - 1) {
          void loadChapter(currentChapter + 1, 0);
        } else if (dx > 0 && currentChapter > 0) {
          void loadChapter(currentChapter - 1, 0);
        }
      }
    },
    { passive: true },
  );

  window.addEventListener('keydown', onKeyDown);

  // Load book manifest & initial chapter
  try {
    manifest = await api.getBookManifest(opts.fileId);
    overlay.querySelector('#er-book-title')!.textContent = manifest.title || opts.title;
    const start = parseLocator(opts.initialLocator, manifest);
    await loadChapter(start.chapter, start.scrollPct);
  } catch (err) {
    const msg = (err as Error).message || 'EPUB konnte nicht geöffnet werden';
    contentEl.innerHTML = `
      <div class="er-loading">
        <div style="font-size:1.1rem;font-weight:700">E-Book konnte im Browser nicht geöffnet werden</div>
        <div style="opacity:0.75">${esc(msg)}</div>
        <a class="btn-primary" style="margin-top:12px;text-decoration:none" href="${streamUrl(opts.fileId)}" target="_blank" rel="noopener noreferrer" download="${esc(opts.fileName || `${opts.title}.epub`)}">⬇ Stattdessen .EPUB herunterladen</a>
      </div>
    `;
    opts.showToast?.(msg);
  }
}
