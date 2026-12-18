/**
 * Vertical right-edge A–Z Scrollbar & Scrub Rail (Chrome 53 / webOS 4.5 + Android Touch + Desktop).
 *
 * Works both by clicking/tapping any letter AND by pressing & dragging vertically along the
 * right edge just like a native scrollbar, complete with a floating letter indicator bubble
 * and automatic scroll-spy highlighting!
 */

export interface AzRailHandle {
  destroy: () => void;
}

export function letterBucket(title: string): string {
  const ch = (title || '')
    .trim()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .charAt(0)
    .toUpperCase();
  return ch >= 'A' && ch <= 'Z' ? ch : '#';
}

export function mountAzRail(opts: {
  /** Letters available in the current sorted dataset, mapped to first item index */
  firstIndexByLetter: Map<string, number>;
  /** Total item count (used for proportional scrubbing + scroll spy) */
  totalItems: number;
  /** Callback to jump to item index (e.g. render chunk up to idx + scrollIntoView) */
  onJumpToIndex: (index: number, instant: boolean) => void;
  /** Optional function returning the currently visible item index during normal scrolling */
  getCurrentVisibleLetter?: () => string | null;
  /** Scroll container to listen on (defaults to window) */
  scrollContainer?: HTMLElement | null;
  /** Host element where the rail & bubble are attached (defaults to document.body) */
  host?: HTMLElement;
  /** Extra CSS class (e.g. 'az-rail-modal' when mounted inside a detail drawer) */
  extraClass?: string;
}): AzRailHandle {
  const {
    firstIndexByLetter,
    onJumpToIndex,
    getCurrentVisibleLetter,
    scrollContainer = null,
    host = document.body,
    extraClass = '',
  } = opts;

  const allAlphabet = ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('')];
  const presentLetters = allAlphabet.filter((l) => firstIndexByLetter.has(l));
  if (presentLetters.length < 2) {
    return { destroy: () => {} };
  }

  const rail = document.createElement('div');
  rail.className = `az-rail${extraClass ? ` ${extraClass}` : ''}`;
  rail.setAttribute('role', 'navigation');
  rail.setAttribute('aria-label', 'A bis Z Schnellauswahl');

  const bubble = document.createElement('div');
  bubble.className = 'az-scrub-bubble hidden';

  rail.innerHTML = allAlphabet
    .map((l) => {
      const has = firstIndexByLetter.has(l);
      return `<button type="button" class="az-rail-letter${has ? '' : ' az-rail-empty'}" data-az="${l}" ${has ? 'data-focusable' : 'tabindex="-1" aria-hidden="true"'}>${l}</button>`;
    })
    .join('');

  host.appendChild(rail);
  host.appendChild(bubble);

  let activeLetter: string | null = null;
  let dragging = false;
  let bubbleTimer: number | null = null;
  let rafScroll = 0;

  const setActiveLetter = (letter: string) => {
    if (activeLetter === letter) return;
    activeLetter = letter;
    const btns = rail.querySelectorAll<HTMLButtonElement>('.az-rail-letter');
    for (let i = 0; i < btns.length; i++) {
      const b = btns[i];
      if (b.dataset.az === letter) b.classList.add('active');
      else b.classList.remove('active');
    }
  };

  const showBubbleAt = (letter: string, clientY: number) => {
    bubble.textContent = letter;
    const clampedY = Math.max(88, Math.min(window.innerHeight - 88, clientY));
    bubble.style.top = `${clampedY}px`;
    bubble.classList.remove('hidden');
    if (bubbleTimer != null) clearTimeout(bubbleTimer);
  };

  const scheduleHideBubble = () => {
    if (bubbleTimer != null) clearTimeout(bubbleTimer);
    bubbleTimer = window.setTimeout(() => {
      bubble.classList.add('hidden');
    }, 520);
  };

  const findNearestAvailableLetter = (rawIdx: number): string | null => {
    const clamped = Math.max(0, Math.min(allAlphabet.length - 1, rawIdx));
    if (firstIndexByLetter.has(allAlphabet[clamped])) return allAlphabet[clamped];
    for (let d = 1; d < allAlphabet.length; d++) {
      if (clamped + d < allAlphabet.length && firstIndexByLetter.has(allAlphabet[clamped + d])) {
        return allAlphabet[clamped + d];
      }
      if (clamped - d >= 0 && firstIndexByLetter.has(allAlphabet[clamped - d])) {
        return allAlphabet[clamped - d];
      }
    }
    return presentLetters[0] ?? null;
  };

  const scrubAtClientY = (clientY: number, instant: boolean) => {
    const rect = rail.getBoundingClientRect();
    if (rect.height <= 4) return;
    const ratio = Math.max(0, Math.min(0.9999, (clientY - rect.top) / rect.height));
    const letter = findNearestAvailableLetter(Math.floor(ratio * allAlphabet.length));
    if (!letter) return;
    showBubbleAt(letter, clientY);
    if (letter !== activeLetter || !instant) {
      setActiveLetter(letter);
      const idx = firstIndexByLetter.get(letter);
      if (idx != null) {
        onJumpToIndex(idx, instant);
      }
    }
  };

  // Click/Enter on individual letter buttons (also works for TV D-Pad OK!)
  rail.addEventListener('click', (e) => {
    const target = (e.target as HTMLElement | null)?.closest<HTMLButtonElement>('[data-az]');
    if (!target || target.classList.contains('az-rail-empty')) return;
    const letter = target.dataset.az!;
    const idx = firstIndexByLetter.get(letter);
    if (idx == null) return;
    setActiveLetter(letter);
    const rect = target.getBoundingClientRect();
    showBubbleAt(letter, rect.top + rect.height / 2);
    scheduleHideBubble();
    onJumpToIndex(idx, false);
  });

  // Mouse drag scrubbing (Desktop + Magic Remote)
  const onMouseDown = (e: MouseEvent) => {
    if (e.button !== 0) return;
    dragging = true;
    rail.classList.add('scrubbing');
    e.preventDefault();
    scrubAtClientY(e.clientY, true);
  };
  const onMouseMove = (e: MouseEvent) => {
    if (!dragging) return;
    e.preventDefault();
    scrubAtClientY(e.clientY, true);
  };
  const onMouseUp = () => {
    if (!dragging) return;
    dragging = false;
    rail.classList.remove('scrubbing');
    scheduleHideBubble();
  };

  // Touch drag scrubbing (Smartphone S25 Ultra + Tablet Tab S7+)
  const onTouchStart = (e: TouchEvent) => {
    if (e.touches.length !== 1) return;
    dragging = true;
    rail.classList.add('scrubbing');
    e.preventDefault();
    scrubAtClientY(e.touches[0].clientY, true);
  };
  const onTouchMove = (e: TouchEvent) => {
    if (!dragging || e.touches.length === 0) return;
    e.preventDefault();
    scrubAtClientY(e.touches[0].clientY, true);
  };
  const onTouchEnd = () => {
    if (!dragging) return;
    dragging = false;
    rail.classList.remove('scrubbing');
    scheduleHideBubble();
  };

  rail.addEventListener('mousedown', onMouseDown);
  window.addEventListener('mousemove', onMouseMove);
  window.addEventListener('mouseup', onMouseUp);
  rail.addEventListener('touchstart', onTouchStart, { passive: false });
  rail.addEventListener('touchmove', onTouchMove, { passive: false });
  rail.addEventListener('touchend', onTouchEnd);
  rail.addEventListener('touchcancel', onTouchEnd);

  // Scroll spy to highlight current letter as the user scrolls normally
  const onScroll = () => {
    if (dragging || !getCurrentVisibleLetter) return;
    if (rafScroll) return;
    rafScroll = requestAnimationFrame(() => {
      rafScroll = 0;
      const cur = getCurrentVisibleLetter();
      if (cur) setActiveLetter(cur);
    });
  };
  const scrollTarget: EventTarget = scrollContainer ?? window;
  scrollTarget.addEventListener('scroll', onScroll, { passive: true });
  if (presentLetters.length > 0) setActiveLetter(presentLetters[0]);

  return {
    destroy: () => {
      if (bubbleTimer != null) clearTimeout(bubbleTimer);
      if (rafScroll) cancelAnimationFrame(rafScroll);
      rail.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', onMouseUp);
      rail.removeEventListener('touchstart', onTouchStart);
      rail.removeEventListener('touchmove', onTouchMove);
      rail.removeEventListener('touchend', onTouchEnd);
      rail.removeEventListener('touchcancel', onTouchEnd);
      scrollTarget.removeEventListener('scroll', onScroll);
      rail.remove();
      bubble.remove();
    },
  };
}
