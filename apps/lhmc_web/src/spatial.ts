/**
 * 10-Foot Smart-TV D-Pad Spatial Navigation Engine (LG webOS 4.5 & 23, Samsung Tizen, Android TV, Keyboard).
 *
 * Designed for genuine Netflix-style element-to-element remote control navigation:
 * - Capture-phase key interception (supports both `e.key` and legacy webOS 4.5 `keyCode` 37–40/13/461)
 * - Strict topmost overlay focus trapping (`#pin-backdrop` > `#account-backdrop` > `#profile-gate` > `#epub-reader-overlay` > `#lightbox-overlay` > `#detail-backdrop` > page)
 * - Carousel-aware horizontal ribbon stepping (never accidentally jumps out of a shelf row on Left/Right!)
 * - Explicit `.tv-focused` highlight + auto-centering vertical/horizontal scroll + cursor hiding during D-Pad navigation
 * - Native LG webOS `cursorStateChange` handling so Magic Remote pointer & D-Pad coexist cleanly
 */

let activeTvFocusedEl: HTMLElement | null = null;
let dpadModeActive = false;

const OVERLAY_PRIORITY_SELECTORS = [
  '#pin-backdrop:not(.hidden)',
  '#account-backdrop:not(.hidden)',
  '#profile-gate:not(.hidden)',
  '#music-now-playing:not(.hidden)',
  '#epub-reader-overlay',
  '#lightbox-overlay:not(.hidden)',
  '#detail-backdrop:not(.hidden)',
];

function getActiveFocusRoot(): ParentNode {
  for (const sel of OVERLAY_PRIORITY_SELECTORS) {
    const el = document.querySelector<HTMLElement>(sel);
    if (el) return el;
  }
  return document;
}

function isVisibleFocusable(el: HTMLElement): boolean {
  if (el.hasAttribute('disabled') || el.getAttribute('aria-hidden') === 'true') return false;
  if (el.classList.contains('hidden')) return false;
  const rect = el.getBoundingClientRect();
  return rect.width > 2 && rect.height > 2;
}

function getFocusableElements(root: ParentNode): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>('[data-focusable]')).filter(isVisibleFocusable);
}

const SUPPORTS_SCROLL_OPTIONS = 'scrollBehavior' in document.documentElement.style;

function findScrollParent(el: HTMLElement, axis: 'x' | 'y'): HTMLElement | null {
  let node = el.parentElement;
  while (node && node !== document.body && node !== document.documentElement) {
    const style = getComputedStyle(node);
    const overflow = axis === 'x' ? style.overflowX : style.overflowY;
    const scrollable =
      axis === 'x' ? node.scrollWidth > node.clientWidth + 2 : node.scrollHeight > node.clientHeight + 2;
    if (scrollable && (overflow === 'auto' || overflow === 'scroll')) return node;
    node = node.parentElement;
  }
  return null;
}

/**
 * Old engines (Chrome 53 on webOS 4.x) interpret `scrollIntoView({...})` as `scrollIntoView(true)`,
 * which pins the element to the very top (hidden behind the fixed topbar). Scroll manually there.
 */
function legacyScrollIntoView(el: HTMLElement, block: ScrollLogicalPosition): void {
  const rect = el.getBoundingClientRect();

  // Horizontal: center inside a carousel / scrollable row
  const xParent = findScrollParent(el, 'x');
  if (xParent) {
    const pRect = xParent.getBoundingClientRect();
    const delta = rect.left + rect.width / 2 - (pRect.left + pRect.width / 2);
    xParent.scrollLeft += delta;
  }

  // Vertical: modal/overlay scroller or the window, keeping clear of the fixed topbar
  const yParent = findScrollParent(el, 'y');
  const topbar = document.querySelector<HTMLElement>('.topbar');
  const topInset = !yParent && topbar ? topbar.getBoundingClientRect().height + 16 : 16;
  const viewTop = yParent ? yParent.getBoundingClientRect().top : 0;
  const viewHeight = yParent ? yParent.clientHeight : window.innerHeight;
  const relTop = rect.top - viewTop;
  const relBottom = rect.bottom - viewTop;

  let delta = 0;
  if (block === 'center') {
    delta = relTop + rect.height / 2 - (topInset + (viewHeight - topInset) / 2);
  } else if (relTop < topInset) {
    delta = relTop - topInset;
  } else if (relBottom > viewHeight - 16) {
    delta = relBottom - viewHeight + 16;
  }
  if (Math.abs(delta) > 1) {
    if (yParent) yParent.scrollTop += delta;
    else window.scrollBy(0, delta);
  }
}

function setTvFocused(el: HTMLElement | null, scrollBlock: ScrollLogicalPosition = 'center'): void {
  if (activeTvFocusedEl && activeTvFocusedEl !== el) {
    activeTvFocusedEl.classList.remove('tv-focused');
  }
  activeTvFocusedEl = el;
  if (!el) return;

  el.classList.add('tv-focused');
  if (el.closest('.topbar')) {
    document.querySelector('.topbar')?.classList.remove('topbar-hidden');
  }
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }

  if (!SUPPORTS_SCROLL_OPTIONS) {
    legacyScrollIntoView(el, scrollBlock);
    return;
  }
  el.scrollIntoView({
    behavior: 'smooth',
    block: scrollBlock,
    inline: 'center',
  });
  // Guarantee focused cards/headers never slip behind the sticky topbar
  if (!el.closest('.topbar') && !findScrollParent(el, 'y')) {
    requestAnimationFrame(() => {
      const topbar = document.querySelector<HTMLElement>('.topbar');
      const minTop = (topbar ? topbar.getBoundingClientRect().bottom : 80) + 18;
      const r = el.getBoundingClientRect();
      if (r.top < minTop) {
        window.scrollBy({ top: r.top - minTop, behavior: 'smooth' });
      }
    });
  }
}

/**
 * Sets or clears the visible TV focus ring inside full-screen overlays (like `#video-overlay`)
 * without scrolling the underlying page.
 */
export function setOverlayTvFocus(el: HTMLElement | null): void {
  if (activeTvFocusedEl && activeTvFocusedEl !== el) {
    activeTvFocusedEl.classList.remove('tv-focused');
  }
  activeTvFocusedEl = el;
  if (!el) return;
  document.body.classList.add('dpad-active');
  el.classList.add('tv-focused');
  try {
    el.focus({ preventScroll: true });
  } catch {
    el.focus();
  }
}

/**
 * Ensures an element in the active view/modal has clear TV focus when TV or D-Pad mode is active.
 */
export function focusFirstInActiveView(preferredSelector?: string): void {
  if (!document.body.classList.contains('tv-mode') && !dpadModeActive) return;
  requestAnimationFrame(() => {
    const root = getActiveFocusRoot();
    if (preferredSelector) {
      const pref = root.querySelector<HTMLElement>(preferredSelector);
      if (pref && isVisibleFocusable(pref)) {
        setTvFocused(pref, 'nearest');
        return;
      }
    }
    const candidates = getFocusableElements(root);
    if (candidates.length === 0) return;
    // Prefer main content card / hero primary button over topbar brand button on Home
    const mainPreferred =
      root === document
        ? candidates.find((el) => el.id === 'hero-play' || el.classList.contains('media-card'))
        : candidates[0];
    setTvFocused(mainPreferred ?? candidates[0], 'nearest');
  });
}

function normalizeDirection(e: KeyboardEvent): 'up' | 'down' | 'left' | 'right' | null {
  const k = e.key;
  const kc = e.keyCode;
  if (k === 'ArrowUp' || k === 'Up' || kc === 38) return 'up';
  if (k === 'ArrowDown' || k === 'Down' || kc === 40) return 'down';
  if (k === 'ArrowLeft' || k === 'Left' || kc === 37) return 'left';
  if (k === 'ArrowRight' || k === 'Right' || kc === 39) return 'right';
  return null;
}

export function initSpatialNavigation(onBack: () => boolean): void {
  let lastPointerX = -1;
  let lastPointerY = -1;

  const enterDpadMode = () => {
    if (!dpadModeActive) {
      dpadModeActive = true;
      document.body.classList.add('dpad-active');
    }
    document.body.classList.add('hide-tv-cursor');
  };

  const revealPointer = () => {
    document.body.classList.remove('hide-tv-cursor');
    if (dpadModeActive && !document.body.classList.contains('tv-mode')) {
      dpadModeActive = false;
      document.body.classList.remove('dpad-active');
      if (activeTvFocusedEl) {
        activeTvFocusedEl.classList.remove('tv-focused');
        activeTvFocusedEl = null;
      }
    }
  };

  // Native LG webOS lifecycle hooks: always activate window on relaunch and mark stage ready
  const palm = (window as unknown as {
    PalmSystem?: {
      activate?: () => void;
      stageReady?: () => void;
      platformBack?: () => void;
    };
  }).PalmSystem;
  try {
    palm?.stageReady?.();
  } catch {
    // Ignore outside webOS
  }
  document.addEventListener('webOSRelaunch', () => {
    try {
      palm?.activate?.();
    } catch {
      // Ignore outside webOS
    }
    focusFirstInActiveView();
  });

  // Native LG webOS Magic Remote cursor visibility event (dismisses pointer on D-Pad press!)
  document.addEventListener('cursorStateChange', (ev: Event) => {
    const detail = (ev as CustomEvent<{ visibility?: boolean }>).detail;
    if (detail?.visibility === false) {
      enterDpadMode();
      focusFirstInActiveView();
    } else if (detail?.visibility === true) {
      revealPointer();
    }
  });

  // Only reveal cursor on intentional pointer motion (> 24px), ignoring tiny jitter on TVs
  window.addEventListener(
    'pointermove',
    (e: PointerEvent) => {
      if (lastPointerX < 0) {
        lastPointerX = e.clientX;
        lastPointerY = e.clientY;
        return;
      }
      const dist = Math.hypot(e.clientX - lastPointerX, e.clientY - lastPointerY);
      if (dist > 24) {
        lastPointerX = e.clientX;
        lastPointerY = e.clientY;
        revealPointer();
      }
    },
    { passive: true },
  );

  // Keep `.tv-focused` in sync with native focus changes
  document.addEventListener('focusin', (e: FocusEvent) => {
    const target = e.target as HTMLElement | null;
    if (target && target.matches?.('[data-focusable]')) {
      if (activeTvFocusedEl && activeTvFocusedEl !== target) {
        activeTvFocusedEl.classList.remove('tv-focused');
      }
      activeTvFocusedEl = target;
      if (dpadModeActive || document.body.classList.contains('tv-mode')) {
        target.classList.add('tv-focused');
      }
    }
  });

  // Capture-phase keydown handler so browser default scrolling/cursor never steals TV remote D-Pad keys!
  window.addEventListener(
    'keydown',
    (e: KeyboardEvent) => {
      const active = document.activeElement as HTMLElement | null;
      const isTextInput =
        active &&
        (active.tagName === 'TEXTAREA' ||
          (active.tagName === 'INPUT' &&
            !['button', 'submit', 'checkbox', 'radio', 'range'].includes(
              (active as HTMLInputElement).type.toLowerCase(),
            )));
      const isRangeInput =
        active &&
        active.tagName === 'INPUT' &&
        (active as HTMLInputElement).type.toLowerCase() === 'range';
      const isSelect = active && active.tagName === 'SELECT';

      const kc = e.keyCode;
      // Back / Escape / LG webOS Back (461) / Tizen Return (10009) / Backspace outside text inputs
      const isBackKey =
        e.key === 'Escape' ||
        e.key === 'BrowserBack' ||
        e.key === 'GoBack' ||
        kc === 461 ||
        kc === 10009 ||
        (e.key === 'Backspace' && !isTextInput);

      if (isBackKey) {
        if ((isTextInput || isSelect || isRangeInput) && active) {
          active.blur();
          e.preventDefault();
          return;
        }
        // Do not close first-visit Profile Gate on Back
        const gateOpen = Boolean(document.querySelector('#profile-gate:not(.hidden)'));
        if (!gateOpen && onBack()) {
          e.preventDefault();
          e.stopPropagation();
          focusFirstInActiveView();
        } else if (!gateOpen && kc === 461 && palm?.platformBack) {
          // On LG webOS with disableBackHistoryAPI, hand root Back back to webOS cleanly
          e.preventDefault();
          e.stopPropagation();
          try {
            palm.platformBack();
          } catch {
            // Ignore
          }
        }
        return;
      }

      // Let full-screen video player handle its own remote keys (except when inside an overlay above it)
      if (document.body.classList.contains('video-open')) {
        return;
      }

      // Allow typing normally in text fields; ArrowDown exits the search bar cleanly onto page items!
      if (isTextInput) {
        if (normalizeDirection(e) === 'down' && active?.id === 'global-search') {
          active.blur();
          e.preventDefault();
          enterDpadMode();
          focusFirstInActiveView('.media-card, #hero-play');
        }
        return;
      }

      const dir = normalizeDirection(e);

      // Let range sliders adjust with Left/Right, while Up/Down moves cleanly to other controls!
      if (isRangeInput && (dir === 'left' || dir === 'right')) {
        return;
      }

      // OK / Enter activation on focused element (guarantees LG webOS / Tizen keyCode 13 triggers click reliably!)
      if (e.key === 'Enter' || kc === 13) {
        const targetEl =
          active && active.matches?.('[data-focusable]')
            ? active
            : activeTvFocusedEl && isVisibleFocusable(activeTvFocusedEl)
              ? activeTvFocusedEl
              : null;
        if (targetEl && targetEl.tagName !== 'SELECT' && targetEl.tagName !== 'INPUT') {
          enterDpadMode();
          e.preventDefault();
          e.stopPropagation();
          targetEl.click();
        }
        return;
      }

      if (!dir) return;

      // For native <select> in TV mode, Up/Down should move focus unless the user opened it
      e.preventDefault();
      e.stopPropagation();
      enterDpadMode();

      const root = getActiveFocusRoot();
      const focusables = getFocusableElements(root);
      if (focusables.length === 0) return;

      const current =
        active && active.matches?.('[data-focusable]') && focusables.includes(active)
          ? active
          : activeTvFocusedEl && focusables.includes(activeTvFocusedEl)
            ? activeTvFocusedEl
            : null;

      if (!current) {
        const startEl =
          root === document
            ? focusables.find((el) => el.id === 'hero-play' || el.classList.contains('media-card')) ??
              focusables[0]
            : focusables[0];
        setTvFocused(startEl, 'nearest');
        return;
      }

      // 1. Netflix-style Horizontal Carousel Ribbon Navigation (smooth Left/Right card-to-card!)
      const parentCarousel = current.closest('.carousel');
      if (parentCarousel && (dir === 'left' || dir === 'right') && current.classList.contains('media-card')) {
        const cards = Array.from(
          parentCarousel.querySelectorAll<HTMLElement>('.media-card[data-focusable]'),
        ).filter(isVisibleFocusable);
        const idx = cards.indexOf(current);
        if (idx >= 0) {
          const nextIdx = dir === 'right' ? idx + 1 : idx - 1;
          if (nextIdx >= 0 && nextIdx < cards.length) {
            setTvFocused(cards[nextIdx], 'nearest');
            return;
          }
          // At edges of carousel, stay put calmly instead of jumping erratically to another row
          return;
        }
      }

      // 2. Topbar horizontal navigation (seamless Left/Right stepping across the single-row topbar!)
      const parentTopbar = current.closest('.topbar');
      if (parentTopbar && (dir === 'left' || dir === 'right')) {
        const topItems = Array.from(
          parentTopbar.querySelectorAll<HTMLElement>('[data-focusable]'),
        ).filter(isVisibleFocusable);
        const idx = topItems.indexOf(current);
        if (idx >= 0) {
          const nextIdx = dir === 'right' ? idx + 1 : idx - 1;
          if (nextIdx >= 0 && nextIdx < topItems.length) {
            setTvFocused(topItems[nextIdx], 'nearest');
            return;
          }
          return;
        }
      }

      // 3. Geometric 2D Spatial Navigation across rows, shelves, grids, and modals
      const curRect = current.getBoundingClientRect();
      const cx = curRect.left + curRect.width / 2;
      const cy = curRect.top + curRect.height / 2;

      let best: HTMLElement | null = null;
      let bestScore = Number.POSITIVE_INFINITY;

      for (const el of focusables) {
        if (el === current) continue;
        // When stepping Up/Down between shelves, skip tiny corner `✕` buttons unless navigating inside the same card wrap
        if (
          (dir === 'up' || dir === 'down') &&
          el.classList.contains('card-remove-btn') &&
          el.closest('.card-action-wrap') !== current.closest('.card-action-wrap')
        ) {
          continue;
        }

        const r = el.getBoundingClientRect();
        const ex = r.left + r.width / 2;
        const ey = r.top + r.height / 2;
        const dx = ex - cx;
        const dy = ey - cy;

        let primary = 0;
        let secondary = 0;
        if (dir === 'right') {
          if (dx <= 8) continue;
          primary = dx;
          secondary = Math.abs(dy);
        } else if (dir === 'left') {
          if (dx >= -8) continue;
          primary = -dx;
          secondary = Math.abs(dy);
        } else if (dir === 'down') {
          if (dy <= 8) continue;
          primary = dy;
          secondary = Math.abs(dx);
        } else {
          if (dy >= -8) continue;
          primary = -dy;
          secondary = Math.abs(dx);
        }

        // Strongly reward horizontally/vertically overlapping targets (column alignment!)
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
        const blockMode: ScrollLogicalPosition =
          dir === 'up' || dir === 'down' ? 'center' : 'nearest';
        setTvFocused(best, blockMode);
      } else if (dir === 'up' && root === document) {
        const topbar = document.querySelector<HTMLElement>('.topbar');
        if (topbar) {
          topbar.classList.remove('topbar-hidden');
          const activeTab =
            topbar.querySelector<HTMLElement>('.nav-tab.active[data-focusable]') ??
            topbar.querySelector<HTMLElement>('[data-focusable]');
          if (activeTab) setTvFocused(activeTab, 'nearest');
        }
      }
    },
    true,
  );
}
