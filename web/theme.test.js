// Static checks of the theme (src/styles.css). For the default tokens and for every block that overrides
// colours (another theme, `prefers-contrast`), in both colour schemes:
// - every colour is defined for light and dark and stays inside the sRGB gamut;
// - the pairs the UI draws on top of each other meet WCAG AA contrast;
// - glucose range colours stay distinguishable under simulated protan, deutan and tritan colour vision.
// - the chart's insulin (`primary`) and carbs (`accent`) colours stay apart from every glucose colour.
// A restyle edits only the theme file; this test keeps it accessible. Runs with `node --test`.
// The candidate design directions (src/catalog/directions.css, dev catalog only; docs/design/README.md) are
// checked like any other theme, alone and together with `prefers-contrast`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import {
  COLOR_TOKEN as TOKEN,
  colorBlocks,
  linearSrgbToOklab,
  oklchToLinearSrgb,
  parseColorTokens,
} from './pwa/oklch.js';

const css = readFileSync(new URL('src/styles.css', import.meta.url), 'utf8');
const directionsCss = readFileSync(new URL('src/catalog/directions.css', import.meta.url), 'utf8');

/** The candidate design directions: the `data-theme` names that src/catalog/directions.css must define. */
const DIRECTIONS = ['signal', 'warm'];

const clamp = (v) => Math.min(1, Math.max(0, v));

const luminance = (color) => {
  const [r, g, b] = oklchToLinearSrgb(color).map(clamp);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

/** WCAG 2 contrast ratio between two OKLCH colours. */
function contrast(x, y) {
  const [hi, lo] = [luminance(x), luminance(y)].sort((p, q) => q - p);
  return (hi + 0.05) / (lo + 0.05);
}

// Full-severity colour-vision deficiency simulation matrices on linear sRGB (Machado, Oliveira and
// Fernandes 2009).
const VISION = {
  typical: [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ],
  protan: [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
  ],
  deutan: [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.01182, 0.04294, 0.968881],
  ],
  tritan: [
    [1.255528, -0.076749, -0.178779],
    [-0.078411, 0.930809, 0.147602],
    [0.004733, 0.691367, 0.3039],
  ],
};

/** Distance in OKLab between two colours as seen with the given colour vision. */
function perceivedDistance(x, y, vision) {
  const seen = (color) => {
    const rgb = oklchToLinearSrgb(color).map(clamp);
    return linearSrgbToOklab(
      VISION[vision].map((row) => clamp(row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2])),
    );
  };
  const [p, q] = [seen(x), seen(y)];
  return Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]);
}

const TEXT = 4.5; // WCAG 1.4.3, normal-size text
const NON_TEXT = 3; // WCAG 1.4.11, borders, focus indicators, marks
// Minimum OKLab distance between any two glucose range colours, with every colour vision above
// (a just-noticeable difference is about 0.02).
const DISTINCT = 0.05;

const GLUCOSE = [
  'glucose-urgent-low',
  'glucose-low',
  'glucose-in-range',
  'glucose-high',
  'glucose-urgent-high',
];

/** [ring, fill] pairs the UI draws for keyboard focus, checked at NON_TEXT (3:1). */
const FOCUS_RINGS = [
  ['on-primary', 'primary'],
  ['on-secondary', 'secondary'],
  ['on-danger', 'danger'],
  ['on-warning', 'warning'],
  ['on-success', 'success'],
  ['focus-ring', 'surface-raised'],
  ['focus-ring', 'surface'],
];

/** [foreground, background, minimum ratio] */
const PAIRS = [
  ...['surface', 'surface-raised'].flatMap((bg) => [
    ['on-surface', bg, TEXT],
    ['muted', bg, TEXT],
    ['primary', bg, TEXT], // links
    ['danger', bg, TEXT], // error text
    ['border', bg, NON_TEXT],
    ['focus-ring', bg, NON_TEXT],
    ...[...GLUCOSE, 'stale'].map((fg) => [fg, bg, TEXT]),
  ]),
  ...['primary', 'secondary', 'accent', 'danger', 'warning', 'success'].map((role) => [
    `on-${role}`,
    role,
    TEXT,
  ]),
  ...FOCUS_RINGS.map(([ring, fill]) => [ring, fill, NON_TEXT]),
];

const [[, defaultBlock], ...overrideBlocks] = colorBlocks(css);
const defaults = parseColorTokens(defaultBlock);

const directionBlocks = colorBlocks(directionsCss);

/**
 * The default theme, every override block of styles.css on top of it (`prefers-contrast`), every design
 * direction, and every direction with each styles.css override on top: the unlayered `prefers-contrast`
 * block wins over a direction, which sits in `@layer theme`. As `[label, tokens]`.
 */
const themes = [
  ['default', defaults],
  ...overrideBlocks.map(([header, body]) => [header, { ...defaults, ...parseColorTokens(body) }]),
  ...directionBlocks.flatMap(([header, body]) => {
    const direction = { ...defaults, ...parseColorTokens(body) };
    return [
      [header, direction],
      ...overrideBlocks.map(([overrideHeader, overrideBody]) => [
        `${header} + ${overrideHeader}`,
        { ...direction, ...parseColorTokens(overrideBody) },
      ]),
    ];
  }),
];

test('contrast() matches known WCAG ratios', () => {
  assert.equal(contrast([1, 0, 0], [0, 0, 0]).toFixed(1), '21.0');
  assert.equal(contrast([0.5, 0, 0], [0.5, 0, 0]), 1);
});

test('perceivedDistance() merges red and green for deutan vision only', () => {
  const red = [0.6, 0.2, 29];
  const green = [0.6, 0.15, 142];
  assert.ok(perceivedDistance(red, green, 'typical') > 0.2);
  assert.ok(perceivedDistance(red, green, 'deutan') < DISTINCT);
});

test('parses light and dark values of colour tokens', () => {
  assert.deepEqual(
    parseColorTokens('--color-x-y: light-dark(oklch(0.5 0.1 20), oklch(0.9 0 0));'),
    { 'x-y': { light: [0.5, 0.1, 20], dark: [0.9, 0, 0] } },
  );
  assert.deepEqual(
    parseColorTokens(
      '--color-scrim: light-dark(oklch(0.15 0.01 260 / 0.45), oklch(0.05 0.01 260 / 0.65));',
    ),
    { scrim: { light: [0.15, 0.01, 260], dark: [0.05, 0.01, 260] } },
  );
});

test('scrim token has light and dark values', () => {
  assert.equal(defaults.scrim?.light.length, 3);
  assert.equal(defaults.scrim?.dark.length, 3);
});

test('finds the default tokens and the override blocks', () => {
  assert.equal(colorBlocks(css)[0][0], '@theme');
  assert.ok(
    themes.some(([label]) => label === ':root'),
    'the prefers-contrast block',
  );
});

test('finds every design direction in src/catalog/directions.css', () => {
  assert.deepEqual(
    directionBlocks.map(([header]) => header),
    DIRECTIONS.map((name) => `:root[data-theme='${name}']`),
  );
});

for (const [file, source] of [
  ['src/styles.css', css],
  ['src/catalog/directions.css', directionsCss],
]) {
  test(`${file}: every colour declaration is a light-dark() pair of oklch() colours`, () => {
    const declared = [...source.matchAll(/--color-[a-z-]+:(?!\s*initial)/g)].length;
    assert.equal([...source.matchAll(TOKEN)].length, declared);
  });
}

test('every checked token exists', () => {
  for (const name of PAIRS.flat().filter((v) => typeof v === 'string')) {
    assert.ok(defaults[name], name);
  }
});

for (const [label, tokens] of themes) {
  for (const scheme of ['light', 'dark']) {
    test(`${label}, ${scheme}: colours are inside the sRGB gamut`, () => {
      const outOfGamut = Object.entries(tokens)
        .filter(([, value]) =>
          oklchToLinearSrgb(value[scheme]).some((c) => c < -0.002 || c > 1.002),
        )
        .map(([name]) => name);
      assert.deepEqual(outOfGamut, []);
    });

    test(`${label}, ${scheme}: pairs meet WCAG AA contrast`, () => {
      const failures = PAIRS.map(([fg, bg, min]) => [
        fg,
        bg,
        min,
        contrast(tokens[fg][scheme], tokens[bg][scheme]),
      ])
        .filter(([, , min, ratio]) => ratio < min)
        .map(([fg, bg, min, ratio]) => `${fg} on ${bg}: ${ratio.toFixed(2)} < ${min}`);
      assert.deepEqual(failures, []);
    });

    test(`${label}, ${scheme}: glucose colours are distinguishable with every colour vision`, () => {
      const failures = [];
      for (const vision of Object.keys(VISION)) {
        GLUCOSE.forEach((x, i) => {
          for (const y of GLUCOSE.slice(i + 1)) {
            const d = perceivedDistance(tokens[x][scheme], tokens[y][scheme], vision);
            if (d < DISTINCT) failures.push(`${vision}: ${x} / ${y}: ${d.toFixed(3)}`);
          }
        });
      }
      assert.deepEqual(failures, []);
    });
  }
}

// The chart draws insulin in `primary` and carbs in `accent` next to the glucose colours, and links and
// buttons use `primary` beside glucose values: neither may be mistaken for a glucose range or for the other.
for (const [label, tokens] of themes) {
  for (const scheme of ['light', 'dark']) {
    test(`${label}, ${scheme}: primary and accent stay apart from the glucose colours and each other`, () => {
      const failures = [];
      const check = (x, y) => {
        const d = perceivedDistance(tokens[x][scheme], tokens[y][scheme], 'typical');
        if (d < DISTINCT) failures.push(`${x} / ${y}: ${d.toFixed(3)}`);
      };
      for (const role of ['primary', 'accent']) {
        for (const glucose of GLUCOSE) check(role, glucose);
      }
      check('primary', 'accent');
      assert.deepEqual(failures, []);
    });
  }
}

// Canvas charts draw their lines and marks over tinted backgrounds: the target band (`glucose-in-range` at
// `bandAlpha`) and the night shading (`muted` at `nightAlpha`), both over the surface. The canvas blends in
// sRGB, so the blend is computed there. Alphas are read from the one place they are tuned.
const chartTheme = readFileSync(new URL('src/components/Chart/theme.ts', import.meta.url), 'utf8');

/** A numeric `CHART_SIZES` entry from src/components/Chart/theme.ts. */
function chartSize(name) {
  const match = new RegExp(`\\b${name}: ([\\d.]+),`).exec(chartTheme);
  assert.ok(match, `CHART_SIZES.${name} not found`);
  return Number(match[1]);
}

const encode = (c) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);
const decode = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);

/** Gamma-encoded sRGB of an OKLCH colour. */
const srgb = (color) => oklchToLinearSrgb(color).map(clamp).map(encode);

/** `top` at `alpha` over `bottom`, both gamma-encoded sRGB (canvas source-over). */
const over = (top, alpha, bottom) => top.map((c, i) => alpha * c + (1 - alpha) * bottom[i]);

const srgbLuminance = (rgb) => {
  const [r, g, b] = rgb.map(decode);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};

function srgbContrast(x, y) {
  const [hi, lo] = [srgbLuminance(x), srgbLuminance(y)].sort((p, q) => q - p);
  return (hi + 0.05) / (lo + 0.05);
}

/**
 * What the chart draws over each background. The line takes a range's colour only between that range's
 * thresholds, so over the target band (80–180 mg/dL by default) it is `glucose-in-range`; the low and high
 * marks next to the band's edges can reach into it; urgent colours (and their dashed limits) stay outside it.
 * The now line (`on-surface`) crosses everything.
 */
const CHART_STROKES = {
  surface: [...GLUCOSE, 'on-surface'],
  night: [...GLUCOSE, 'on-surface'],
  band: ['glucose-low', 'glucose-in-range', 'glucose-high', 'on-surface'],
  'band at night': ['glucose-low', 'glucose-in-range', 'glucose-high', 'on-surface'],
};

test('the chart alphas are read from Chart/theme.ts', () => {
  assert.ok(chartSize('bandAlpha') > 0 && chartSize('bandAlpha') < 1);
  assert.ok(chartSize('nightAlpha') > 0 && chartSize('nightAlpha') < 1);
});

for (const [label, tokens] of themes) {
  for (const scheme of ['light', 'dark']) {
    test(`${label}, ${scheme}: chart lines keep 3:1 over the target band and the night shading`, () => {
      const surface = srgb(tokens.surface[scheme]);
      const band = (bg) =>
        over(srgb(tokens['glucose-in-range'][scheme]), chartSize('bandAlpha'), bg);
      const night = over(srgb(tokens.muted[scheme]), chartSize('nightAlpha'), surface);
      const backgrounds = {
        surface,
        band: band(surface),
        night,
        'band at night': band(night),
      };
      const failures = [];
      for (const [name, bg] of Object.entries(backgrounds)) {
        for (const stroke of CHART_STROKES[name]) {
          const ratio = srgbContrast(srgb(tokens[stroke][scheme]), bg);
          if (ratio < NON_TEXT) failures.push(`${stroke} on ${name}: ${ratio.toFixed(2)}`);
        }
      }
      assert.deepEqual(failures, []);
    });
  }
}
