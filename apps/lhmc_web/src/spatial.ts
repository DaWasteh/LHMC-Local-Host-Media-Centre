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

export type SpatialDirection = 'up' | 'down' | 'left' | 'right';

interface PalmSystemBridge {
  activate?: () => void;
  stageReady?: () => void;
  platformBack?: () => void;
}

interface ActiveElementKind {
  isTextInput: boolean;
  isRangeInput: boolean;
  isSelect: boolean;
}

export interface GeometricFocusOptions {
  minDelta?: number;
  skipElement?: (el: HTMLElement) => boolean;
}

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

const SUPPORTS_SCROLL_OPTIONS = 'scrollBehavior' in document.documentElement.style;

function getPalmSystem(): PalmSystemBridge | undefined {
  return (window as unknown as { PalmSystem?: PalmSystemBridge }).PalmSystem;
}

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

/**
 * Shared 2D geometric spatial focus selector used by both page D-Pad navigation and video OSD navigation.
 * Strongly rewards targets that overlap along the orthogonal axis (column/row alignment).
 */
export function findBestGeometricFocusTarget(
  current: HTMLElement,
  focusables: HTMLElement[],
  dir: SpatialDirection,
  options: GeometricFocusOptions = {},
): HTMLElement | null {
  const minDelta = options.minDelta ?? 8;
  const curRect = current.getBoundingClientRect();
  const cx = curRect.left + curRect.width / 2;
  const cy = curRect.top + curRect.height / 2;

  let best: HTMLElement | null = null;
  let bestScore = Number.POSITIVE_INFINITY;

  for (const el of focusables) {
    if (el === current || options.skipElement?.(el)) continue;

    const r = el.getBoundingClientRect();
    const dx = r.left + r.width / 2 - cx;
    const dy = r.top + r.height / 2 - cy;

    const delta = computeDirectionalDelta(dx, dy, dir, minDelta);
    if (!delta) continue;

    const overlap =
      dir === 'up' || dir === 'down'
        ? r.left < curRect.right && r.right > curRect.left
        : r.top < curRect.bottom && r.bottom > curRect.top;

    const score = (delta.primary + delta.secondary * 2.4) * (overlap ? 0.55 : 1.0);
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  return best;
}

function computeDirectionalDelta(
  dx: number,
  dy: number,
  dir: SpatialDirection,
  minDelta: number,
): { primary: number; secondary: number } | null {
  if (dir === 'right') return dx > minDelta ? { primary: dx, secondary: Math.abs(dy) } : null;
  if (dir === 'left') return dx < -minDelta ? { primary: -dx, secondary: Math.abs(dy) } : null;
  if (dir === 'down') return dy > minDelta ? { primary: dy, secondary: Math.abs(dx) } : null;
  return dy < -minDelta ? { primary: -dy, secondary: Math.abs(dx) } : null;
}

/**
 * Steps Left/Right strictly within a single-row container (carousel, topbar, OSD button bar).
 * Returns `{ handled: true, target }` when `current` is inside the container so edges stay put cleanly.
 */
export function stepLinearFocusRibbon(
  container: Element,
  selector: string,
  current: HTMLElement,
  dir: 'left' | 'right',
  isVisible: (el: HTMLElement) => boolean = isVisibleFocusable,
): { handled: boolean; target: HTMLElement | null } {
  const items = Array.from(container.querySelectorAll<HTMLElement>(selector)).filter(isVisible);
  const idx = items.indexOf(current);
  if (idx < 0) return { handled: false, target: null };
  const nextIdx = dir === 'right' ? idx + 1 : idx - 1;
  return {
    handled: true,
    target: nextIdx >= 0 && nextIdx < items.length ? items[nextIdx] : null,
  };
}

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

  const xParent = findScrollParent(el, 'x');
  if (xParent) {
    const pRect = xParent.getBoundingClientRect();
    xParent.scrollLeft += rect.left + rect.width / 2 - (pRect.left + pRect.width / 2);
  }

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
  el.scrollIntoView({ behavior: 'smooth', block: scrollBlock, inline: 'center' });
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
    const mainPreferred =
      root === document
        ? candidates.find((el) => el.id === 'hero-play' || el.classList.contains('media-card'))
        : candidates[0];
    setTvFocused(mainPreferred ?? candidates[0], 'nearest');
  });
}

function normalizeDirection(e: KeyboardEvent): SpatialDirection | null {
  const k = e.key;
  const kc = e.keyCode;
  if (k === 'ArrowUp' || k === 'Up' || kc === 38) return 'up';
  if (k === 'ArrowDown' || k === 'Down' || kc === 40) return 'down';
  if (k === 'ArrowLeft' || k === 'Left' || kc === 37) return 'left';
  if (k === 'ArrowRight' || k === 'Right' || kc === 39) return 'right';
  return null;
}

function classifyActiveElement(active: HTMLElement | null): ActiveElementKind {
  if (!active) return { isTextInput: false, isRangeInput: false, isSelect: false };
  const inputType = active.tagName === 'INPUT' ? (active as HTMLInputElement).type.toLowerCase() : '';
  const isTextInput =
    active.tagName === 'TEXTAREA' ||
    (active.tagName === 'INPUT' && !['button', 'submit', 'checkbox', 'radio', 'range'].includes(inputType));
  return {
    isTextInput,
    isRangeInput: inputType === 'range',
    isSelect: active.tagName === 'SELECT',
  };
}

function isBackKeyEvent(e: KeyboardEvent, isTextInput: boolean): boolean {
  const kc = e.keyCode;
  return (
    e.key === 'Escape' ||
    e.key === 'BrowserBack' ||
    e.key === 'GoBack' ||
    kc === 461 ||
    kc === 10009 ||
    (e.key === 'Backspace' && !isTextInput)
  );
}

function handleBackKey(
  e: KeyboardEvent,
  active: HTMLElement | null,
  kind: ActiveElementKind,
  onBack: () => boolean,
  palm: PalmSystemBridge | undefined,
): void {
  if ((kind.isTextInput || kind.isSelect || kind.isRangeInput) && active) {
    active.blur();
    e.preventDefault();
    return;
  }
  const gateOpen = Boolean(document.querySelector('#profile-gate:not(.hidden)'));
  if (gateOpen) return;

  if (onBack()) {
    e.preventDefault();
    e.stopPropagation();
    focusFirstInActiveView();
  } else if (e.keyCode === 461 && palm?.platformBack) {
    e.preventDefault();
    e.stopPropagation();
    try {
      palm.platformBack();
    } catch {
      // Ignore
    }
  }
}

function handleEnterKey(
  e: KeyboardEvent,
  active: HTMLElement | null,
  enterDpadMode: () => void,
): void {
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
}

function tryHorizontalRibbonStep(current: HTMLElement, dir: SpatialDirection): boolean {
  if (dir !== 'left' && dir !== 'right') return false;

  const parentCarousel = current.closest('.carousel');
  if (parentCarousel && current.classList.contains('media-card')) {
    const step = stepLinearFocusRibbon(parentCarousel, '.media-card[data-focusable]', current, dir);
    if (step.handled) {
      if (step.target) setTvFocused(step.target, 'nearest');
      return true;
    }
  }

  const parentTopbar = current.closest('.topbar');
  if (parentTopbar) {
    const step = stepLinearFocusRibbon(parentTopbar, '[data-focusable]', current, dir);
    if (step.handled) {
      if (step.target) setTvFocused(step.target, 'nearest');
      return true;
    }
  }

  return false;
}

function focusTopbarFallback(): void {
  const topbar = document.querySelector<HTMLElement>('.topbar');
  if (!topbar) return;
  topbar.classList.remove('topbar-hidden');
  const activeTab =
    topbar.querySelector<HTMLElement>('.nav-tab.active[data-focusable]') ??
    topbar.querySelector<HTMLElement>('[data-focusable]');
  if (activeTab) setTvFocused(activeTab, 'nearest');
}

function handleSpatialDirection(
  e: KeyboardEvent,
  active: HTMLElement | null,
  dir: SpatialDirection,
  enterDpadMode: () => void,
): void {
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

  if (tryHorizontalRibbonStep(current, dir)) return;

  const best = findBestGeometricFocusTarget(current, focusables, dir, {
    minDelta: 8,
    skipElement: (el) =>
      (dir === 'up' || dir === 'down') &&
      el.classList.contains('card-remove-btn') &&
      el.closest('.card-action-wrap') !== current.closest('.card-action-wrap'),
  });

  if (best) {
    setTvFocused(best, dir === 'up' || dir === 'down' ? 'center' : 'nearest');
  } else if (dir === 'up' && root === document) {
    focusTopbarFallback();
  }
}

function wireWebOsAndPointerHooks(
  palm: PalmSystemBridge | undefined,
  enterDpadMode: () => void,
  revealPointer: () => void,
): void {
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

  document.addEventListener('cursorStateChange', (ev: Event) => {
    const detail = (ev as CustomEvent<{ visibility?: boolean }>).detail;
    if (detail?.visibility === false) {
      enterDpadMode();
      focusFirstInActiveView();
    } else if (detail?.visibility === true) {
      revealPointer();
    }
  });

  let lastPointerX = -1;
  let lastPointerY = -1;
  window.addEventListener(
    'pointermove',
    (e: PointerEvent) => {
      if (lastPointerX < 0) {
        lastPointerX = e.clientX;
        lastPointerY = e.clientY;
        return;
      }
      if (Math.hypot(e.clientX - lastPointerX, e.clientY - lastPointerY) > 24) {
        lastPointerX = e.clientX;
        lastPointerY = e.clientY;
        revealPointer();
      }
    },
    { passive: true },
  );
}

export function initSpatialNavigation(onBack: () => boolean): void {
  const palm = getPalmSystem();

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

  wireWebOsAndPointerHooks(palm, enterDpadMode, revealPointer);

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

  window.addEventListener(
    'keydown',
    (e: KeyboardEvent) => {
      const active = document.activeElement as HTMLElement | null;
      const kind = classifyActiveElement(active);

      if (isBackKeyEvent(e, kind.isTextInput)) {
        handleBackKey(e, active, kind, onBack, palm);
        return;
      }
      if (document.body.classList.contains('video-open')) return;

      const dir = normalizeDirection(e);
      if (kind.isTextInput) {
        if (dir === 'down' && active?.id === 'global-search') {
          active.blur();
          e.preventDefault();
          enterDpadMode();
          focusFirstInActiveView('.media-card, #hero-play');
        }
        return;
      }
      if (kind.isRangeInput && (dir === 'left' || dir === 'right')) return;

      if (e.key === 'Enter' || e.keyCode === 13) {
        handleEnterKey(e, active, enterDpadMode);
        return;
      }
      if (dir) {
        handleSpatialDirection(e, active, dir, enterDpadMode);
      }
    },
    true,
  );
}
