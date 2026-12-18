export function esc(s: string | null | undefined): string {
  if (!s) return '';
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export function safeCssColor(raw: string | null | undefined, fallback = '#e50914'): string {
  const trimmed = (raw ?? '').trim();
  return /^#[0-9a-fA-F]{6}$/.test(trimmed) ? trimmed : fallback;
}

export function hashHue(seed: string): string {
  let h = 0;
  for (let i = 0; i < seed.length; i++) {
    h = (h * 31 + seed.charCodeAt(i)) >>> 0;
  }
  const palette = ['#2a1a2e', '#1a2638', '#2c1e1a', '#172b28', '#24213b', '#2e2219', '#1b2836'];
  return palette[h % palette.length];
}

export function formatBytes(bytes: number): string {
  if (bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val.toFixed(val >= 100 || idx === 0 ? 0 : 1)} ${units[idx]}`;
}

export function formatDuration(ms: number | null | undefined): string {
  if (!ms || ms <= 0) return '';
  const totalSec = Math.floor(ms / 1000);
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

/**
 * Safely binds image error fallbacks via DOM event listeners (zero inline `onerror="..."` strings,
 * completely eliminating Stored XSS risks from media titles!).
 *
 * Supported `data-img-fallback` modes:
 * - `"remove"`: removes the failed `<img>` so the underlying poster fallback card is revealed.
 * - `"hide"`: sets `display: none` (e.g. hero backdrop).
 * - `"hero-title"`: replaces failed logo `<img>` with `<h1 class="hero-title">` using `textContent`.
 */
export function bindImageFallbacks(root: ParentNode): void {
  root.querySelectorAll<HTMLImageElement>('img[data-img-fallback]').forEach((img) => {
    const mode = img.dataset.imgFallback;
    const handleError = () => {
      if (mode === 'hide') {
        img.style.display = 'none';
      } else if (mode === 'hero-title') {
        const h1 = document.createElement('h1');
        h1.className = 'hero-title';
        h1.textContent = img.dataset.heroTitle || img.alt || '';
        img.replaceWith(h1);
      } else {
        img.remove();
      }
    };
    if (img.complete && img.naturalWidth === 0) {
      handleError();
    } else {
      img.addEventListener('error', handleError, { once: true });
    }
  });
}
