// Static checks of the theme (src/styles.css). For the default tokens and for every block that overrides
// colours (another theme, `prefers-contrast`), in both colour schemes:
// - every colour is defined for light and dark and stays inside the sRGB gamut;
// - the pairs the UI draws on top of each other meet WCAG AA contrast;
// - glucose range colours stay distinguishable under simulated protan, deutan and tritan colour vision.
// A restyle edits only the theme file; this test keeps it accessible. Runs with `node --test`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const css = readFileSync(new URL('src/styles.css', import.meta.url), 'utf8');

const OKLCH = String.raw`oklch\(\s*([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+))?\s*\)`;
const TOKEN = new RegExp(
  String.raw`--color-([a-z-]+):\s*light-dark\(\s*${OKLCH}\s*,\s*${OKLCH}\s*\)`,
  'g',
);

/** `{ name: { light: [L, C, h], dark: [L, C, h] } }` for every `--color-<name>: light-dark(oklch(), oklch())`. */
function parseColorTokens(source) {
  const tokens = {};
  for (const m of source.matchAll(TOKEN)) {
    tokens[m[1]] = {
      light: m.slice(2, 5).map(Number),
      dark: m.slice(6, 9).map(Number),
    };
  }
  return tokens;
}

/** Innermost `{…}` blocks that declare colours, as `[header, body]`; the first is `@theme`. */
function colorBlocks(source) {
  const withoutComments = source.replace(/\/\*[\s\S]*?\*\//g, '');
  return [...withoutComments.matchAll(/([^{};]*)\{([^{}]*--color-[a-z-]+:[^{}]*)\}/g)].map((m) => [
    m[1].trim(),
    m[2],
  ]);
}

/** OKLCH to linear-light sRGB (https://bottosson.github.io/posts/oklab/). */
function oklchToLinearSrgb([L, C, h]) {
  const a = C * Math.cos((h * Math.PI) / 180);
  const b = C * Math.sin((h * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

/** Linear-light sRGB to OKLab. */
function linearSrgbToOklab([r, g, b]) {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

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
];

const [[, defaultBlock], ...overrideBlocks] = colorBlocks(css);
const defaults = parseColorTokens(defaultBlock);

/** The default theme and every override block applied on top of it, as `[label, tokens]`. */
const themes = [
  ['default', defaults],
  ...overrideBlocks.map(([header, body]) => [header, { ...defaults, ...parseColorTokens(body) }]),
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

test('every colour declaration is a light-dark() pair of oklch() colours', () => {
  const declared = [...css.matchAll(/--color-[a-z-]+:(?!\s*initial)/g)].length;
  assert.equal([...css.matchAll(TOKEN)].length, declared);
});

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
