import type { Range } from './data';

export const RANGE_VAR: Record<Range, string> = {
  'urgent-low': '--color-glucose-urgent-low',
  low: '--color-glucose-low',
  'in-range': '--color-glucose-in-range',
  high: '--color-glucose-high',
  'urgent-high': '--color-glucose-urgent-high',
};

export interface Colors {
  surface: string;
  text: string;
  muted: string;
  border: string;
  line: string;
  band: string; // target band fill (translucent)
  accent: string; // primary: the line in the clean style
  grid: string; // subtle grid lines
  night: string; // night-hours shading (fancy)
  low: string;
  high: string;
  range: Record<Range, string>;
}

/** Token references for SVG renderers: `var(--color-…)` straight from web/src/styles.css. */
export function cssVarColors(): Colors {
  return {
    surface: 'var(--color-surface-raised)',
    text: 'var(--color-on-surface)',
    muted: 'var(--color-muted)',
    border: 'var(--color-border)',
    line: 'var(--color-on-surface)',
    band: 'color-mix(in oklch, var(--color-glucose-in-range) 18%, transparent)',
    accent: 'var(--color-primary)',
    grid: 'color-mix(in oklch, var(--color-border) 55%, transparent)',
    night: 'color-mix(in oklch, var(--color-muted) 7%, transparent)',
    low: 'var(--color-glucose-low)',
    high: 'var(--color-glucose-high)',
    range: Object.fromEntries(
      Object.entries(RANGE_VAR).map(([k, v]) => [k, `var(${v})`]),
    ) as Record<Range, string>,
  };
}

/**
 * Resolved colours for canvas renderers, which can't read CSS variables: a probe element inside the themed
 * wrapper turns each `light-dark(…)` token into a concrete colour (CSSOM only, so the CSP allows it).
 */
export function resolvedColors(host: Element): Colors {
  const probe = document.createElement('span');
  host.appendChild(probe);
  // Canvas libraries parse colours themselves (ECharts/zrender, uPlot) and don't know oklch(); paint the
  // computed colour onto a 1×1 canvas and read it back as rgba().
  const ctx = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  if (!ctx) throw new Error('2D canvas unavailable');
  const resolve = (value: string) => {
    probe.style.color = value;
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = getComputedStyle(probe).color;
    ctx.fillRect(0, 0, 1, 1);
    const [r = 0, g = 0, b = 0, a = 255] = ctx.getImageData(0, 0, 1, 1).data;
    return `rgba(${String(r)}, ${String(g)}, ${String(b)}, ${(a / 255).toFixed(3)})`;
  };
  const vars = cssVarColors();
  const out: Colors = {
    surface: resolve(vars.surface),
    text: resolve(vars.text),
    muted: resolve(vars.muted),
    border: resolve(vars.border),
    line: resolve(vars.line),
    band: resolve(vars.band),
    accent: resolve(vars.accent),
    grid: resolve(vars.grid),
    night: resolve(vars.night),
    low: resolve(vars.low),
    high: resolve(vars.high),
    range: Object.fromEntries(
      Object.entries(vars.range).map(([k, v]) => [k, resolve(v)]),
    ) as Record<Range, string>,
  };
  probe.remove();
  return out;
}

/** The same rgba() colour with another alpha (for canvas gradients built from resolved tokens). */
export function withAlpha(rgba: string, alpha: number): string {
  return rgba.replace(/,\s*[\d.]+\)$/, `, ${alpha.toFixed(3)})`);
}
