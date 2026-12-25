import type { GlucoseRange } from '../../glucose/format';

/**
 * Theme tokens resolved to concrete colours for the canvas. A canvas chart cannot read CSS
 * variables, `light-dark()` or `oklch()`, so each token is read as the computed `color` of a probe inside
 * the element the chart sits in (that picks up a forced light/dark scheme on any ancestor, the contrast
 * theme and forced colours) and converted to `rgba()`.
 */
export interface ChartTheme {
  surface: string;
  surfaceRaised: string;
  onSurface: string;
  muted: string;
  border: string;
  primary: string;
  accent: string;
  range: Record<GlucoseRange, string>;
  /** `font-body`. */
  fontFamily: string;
  /** The host's font size in px (`text-sm` on the host), so canvas text follows the user's font size. */
  fontSize: number;
  /** `prefers-reduced-motion: reduce`: no chart animation. */
  reducedMotion: boolean;
  /** `forced-colors: active`: tints are left out, lines stay. */
  forcedColors: boolean;
}

type ColorToken =
  'surface' | 'surfaceRaised' | 'onSurface' | 'muted' | 'border' | 'primary' | 'accent';

/** One probe per token, reading the token through `color` so forced colours apply as on any text. */
const tokenProbeClasses: Record<ColorToken, string> = {
  surface: 'text-surface',
  surfaceRaised: 'text-surface-raised',
  onSurface: 'text-on-surface',
  muted: 'text-muted',
  border: 'text-border',
  primary: 'text-primary',
  accent: 'text-accent',
};

const rangeProbeClasses: Record<GlucoseRange, string> = {
  'urgent-low': 'text-glucose-urgent-low',
  low: 'text-glucose-low',
  'in-range': 'text-glucose-in-range',
  high: 'text-glucose-high',
  'urgent-high': 'text-glucose-urgent-high',
};

/** Numeric sizes of every chart, in CSS px (alphas 0–1, durations ms). The only place they are tuned. */
export const CHART_SIZES = {
  /** Drawn reading and treatment marks (>= 10 px, data graphics rule). */
  mark: 12,
  /** Outline width of outlined marks and of threshold lines (>= 1.5 px). */
  stroke: 1.5,
  /** The glucose line. */
  line: 2,
  /** Target band fill alpha (theme.test.js reads it for the line's contrast). */
  bandAlpha: 0.16,
  /** Night shading fill alpha (theme.test.js reads it for the line's contrast). */
  nightAlpha: 0.1,
  /** Dash and gap of the threshold and "now" lines. */
  dash: 4,
  /** Time-in-range strip thickness under the overview. */
  strip: 4,
  /** Overview slider height (>= 44 px: the grips are as tall). */
  overview: 44,
  /** Gap between the plot and the overview. */
  gap: 8,
  /** One row of the treatment lane. */
  laneRow: 16,
  /** Room for the y labels left of the plots, and padding right of them (room for the slider grip). */
  insetLeft: 48,
  insetRight: 24,
  /** Space above the plot area. */
  insetTop: 8,
  /** Gap between the tooltip and the reading it describes. */
  tooltipOffset: 12,
} as const;

/** Media queries whose change can change a resolved colour or the motion preference. */
const MEDIA_QUERIES = [
  '(prefers-color-scheme: dark)',
  '(prefers-contrast: more)',
  '(forced-colors: active)',
  '(prefers-reduced-motion: reduce)',
];

/** Attributes that switch the scheme or theme for a subtree (see web/src/styles.css). */
const THEME_ATTRIBUTES = ['data-color-scheme', 'data-theme'];

/** Resolves the theme for a chart inside `host`. CSSOM only (class names, computed style): the CSP allows it. */
export function resolveChartTheme(host: HTMLElement): ChartTheme {
  const context = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const toRgba = (color: string): string => {
    if (!context) {
      return color;
    }
    context.clearRect(0, 0, 1, 1);
    context.fillStyle = color;
    context.fillRect(0, 0, 1, 1);
    const [r = 0, g = 0, b = 0, a = 255] = context.getImageData(0, 0, 1, 1).data;
    return `rgba(${String(r)}, ${String(g)}, ${String(b)}, ${String(Math.round((a / 255) * 1000) / 1000)})`;
  };
  const probe = document.createElement('span');
  probe.hidden = true;
  host.appendChild(probe);
  // Every probe names its token, so styles.css can give it a system colour under forced colours (Canvas for
  // surfaces, GrayText for muted, Highlight for primary); otherwise every token reads as CanvasText.
  const read = (token: string, className: string): string => {
    probe.dataset.chartProbe = token;
    probe.className = className;
    return toRgba(getComputedStyle(probe).color);
  };
  const tokens = Object.fromEntries(
    Object.entries(tokenProbeClasses).map(([token, className]) => [token, read(token, className)]),
  ) as Record<ColorToken, string>;
  const range = (key: GlucoseRange) => read(key, rangeProbeClasses[key]);
  const theme: ChartTheme = {
    ...tokens,
    range: {
      'urgent-low': range('urgent-low'),
      low: range('low'),
      'in-range': range('in-range'),
      high: range('high'),
      'urgent-high': range('urgent-high'),
    },
    fontFamily: getComputedStyle(host).fontFamily,
    fontSize: hostFontSize(host),
    reducedMotion: matchMedia('(prefers-reduced-motion: reduce)').matches,
    forcedColors: matchMedia('(forced-colors: active)').matches,
  };
  probe.remove();
  return theme;
}

/** The host's computed font size in px. */
export function hostFontSize(host: HTMLElement): number {
  return Number.parseFloat(getComputedStyle(host).fontSize) || 14;
}

/** The same `rgba()` colour with another alpha. */
export function withAlpha(rgba: string, alpha: number): string {
  return rgba.replace(/,\s*[\d.]+\)$/, `, ${String(alpha)})`);
}

/**
 * Calls `onChange` when the resolved theme may have changed: light/dark, contrast, forced colours or
 * motion preference, or a `data-color-scheme` / `data-theme` switch anywhere in the document.
 * Returns the unsubscribe function.
 */
export function subscribeThemeChanges(onChange: () => void): () => void {
  const queries = MEDIA_QUERIES.map((query) => matchMedia(query));
  for (const query of queries) {
    query.addEventListener('change', onChange);
  }
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: THEME_ATTRIBUTES,
    subtree: true,
  });
  return () => {
    for (const query of queries) {
      query.removeEventListener('change', onChange);
    }
    observer.disconnect();
  };
}
