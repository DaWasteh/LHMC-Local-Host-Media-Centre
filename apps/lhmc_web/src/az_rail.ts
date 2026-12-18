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

const AZ_ALPHABET = ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('')];

function findNearestAvailableLetter(
  firstIndexByLetter: Map<string, number>,
  presentLetters: string[],
  rawIdx: number,
): string | null {
  const clamped = Math.max(0, Math.min(AZ_ALPHABET.length - 1, rawIdx));
  if (firstIndexByLetter.has(AZ_ALPHABET[clamped])) return AZ_ALPHABET[clamped];
  for (let d = 1; d < AZ_ALPHABET.length; d++) {
    if (clamped + d < AZ_ALPHABET.length && firstIndexByLetter.has(AZ_ALPHABET[clamped + d])) {
      return AZ_ALPHABET[clamped + d];
    }
    if (clamped - d >= 0 && firstIndexByLetter.has(AZ_ALPHABET[clamped - d])) {
      return AZ_ALPHABET[clamped - d];
    }
  }
  return presentLetters[0] ?? null;
}

function attachAzRailScrubListeners(
  rail: HTMLElement,
  scrubAtClientY: (clientY: number, instant: boolean) => void,
  onDragEnd: () => void,
): { isDragging: () => boolean; detach: () => void } {
  let dragging = false;

  const startDrag = (clientY: number, e: Event) => {
    dragging = true;
    rail.classList.add('scrubbing');
    e.preventDefault();
    scrubAtClientY(clientY, true);
  };
  const endDrag = () => {
    if (!dragging) return;
    dragging = false;
    rail.classList.remove('scrubbing');
    onDragEnd();
  };

  const onMouseDown = (e: MouseEvent) => {
    if (e.button === 0) startDrag(e.clientY, e);
  };
  const onMouseMove = (e: MouseEvent) => {
    if (!dragging) return;
    e.preventDefault();
    scrubAtClientY(e.clientY, true);
  };
  const onTouchStart = (e: TouchEvent) => {
    if (e.touches.length === 1) startDrag(e.touches[0].clientY, e);
  };
  const onTouchMove = (e: TouchEvent) => {
    if (!dragging || e.touches.length === 0) return;
    e.preventDefault();
    scrubAtClientY(e.touches[0].clientY, true);
  };

  rail.addEventListener('mousedown', onMouseDown);
  window.addEventListener('mousemove', onMouseMove);
  window.addEventListener('mouseup', endDrag);
  rail.addEventListener('touchstart', onTouchStart, { passive: false });
  rail.addEventListener('touchmove', onTouchMove, { passive: false });
  rail.addEventListener('touchend', endDrag);
  rail.addEventListener('touchcancel', endDrag);

  return {
    isDragging: () => dragging,
    detach: () => {
      rail.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('mousemove', onMouseMove);
      window.removeEventListener('mouseup', endDrag);
      rail.removeEventListener('touchstart', onTouchStart);
      rail.removeEventListener('touchmove', onTouchMove);
      rail.removeEventListener('touchend', endDrag);
      rail.removeEventListener('touchcancel', endDrag);
    },
  };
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

  const presentLetters = AZ_ALPHABET.filter((l) => firstIndexByLetter.has(l));
  if (presentLetters.length < 2) return { destroy: () => {} };

  const rail = document.createElement('div');
  rail.className = `az-rail${extraClass ? ` ${extraClass}` : ''}`;
  rail.setAttribute('role', 'navigation');
  rail.setAttribute('aria-label', 'A bis Z Schnellauswahl');
  rail.innerHTML = AZ_ALPHABET.map((l) => {
    const has = firstIndexByLetter.has(l);
    return `<button type="button" class="az-rail-letter${has ? '' : ' az-rail-empty'}" data-az="${l}" ${has ? 'data-focusable' : 'tabindex="-1" aria-hidden="true"'}>${l}</button>`;
  }).join('');

  const bubble = document.createElement('div');
  bubble.className = 'az-scrub-bubble hidden';
  host.appendChild(rail);
  host.appendChild(bubble);

  let activeLetter: string | null = null;
  let bubbleTimer: number | null = null;
  let rafScroll = 0;

  const setActiveLetter = (letter: string) => {
    if (activeLetter === letter) return;
    activeLetter = letter;
    rail.querySelectorAll<HTMLButtonElement>('.az-rail-letter').forEach((b) => {
      b.classList.toggle('active', b.dataset.az === letter);
    });
  };
  const showBubbleAt = (letter: string, clientY: number) => {
    bubble.textContent = letter;
    bubble.style.top = `${Math.max(88, Math.min(window.innerHeight - 88, clientY))}px`;
    bubble.classList.remove('hidden');
    if (bubbleTimer != null) clearTimeout(bubbleTimer);
  };
  const scheduleHideBubble = () => {
    if (bubbleTimer != null) clearTimeout(bubbleTimer);
    bubbleTimer = window.setTimeout(() => bubble.classList.add('hidden'), 520);
  };

  const scrubAtClientY = (clientY: number, instant: boolean) => {
    const rect = rail.getBoundingClientRect();
    if (rect.height <= 4) return;
    const ratio = Math.max(0, Math.min(0.9999, (clientY - rect.top) / rect.height));
    const letter = findNearestAvailableLetter(
      firstIndexByLetter,
      presentLetters,
      Math.floor(ratio * AZ_ALPHABET.length),
    );
    if (!letter) return;
    showBubbleAt(letter, clientY);
    if (letter !== activeLetter || !instant) {
      setActiveLetter(letter);
      const idx = firstIndexByLetter.get(letter);
      if (idx != null) onJumpToIndex(idx, instant);
    }
  };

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

  const scrubCtrl = attachAzRailScrubListeners(rail, scrubAtClientY, scheduleHideBubble);

  const onScroll = () => {
    if (scrubCtrl.isDragging() || !getCurrentVisibleLetter || rafScroll) return;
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
      scrubCtrl.detach();
      scrollTarget.removeEventListener('scroll', onScroll);
      rail.remove();
      bubble.remove();
    },
  };
}
