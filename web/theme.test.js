// Static checks of the theme (src/styles.css). For the default tokens and for every block that overrides
// colours (another theme, `prefers-contrast`), in both colour schemes:
// - every colour is defined for light and dark and stays inside the sRGB gamut;
// - the pairs the UI draws on top of each other meet WCAG AA contrast;
// - glucose range colours stay distinguishable under simulated protan, deutan and tritan colour vision.
// - the chart's insulin (`primary`) and carbs (`accent`) colours stay apart from every glucose colour.
// A restyle edits only the theme file; this test keeps it accessible. Runs with `node --test`.
// The candidate design directions (src/catalog/directions.css, dev catalog only; docs/design/README.md) and the
// example theme (src/catalog/example-theme.css) are checked like any other theme, alone and together with
// `prefers-contrast`.
// Then the structure of the two layers (shared tokens, component variables): values that refer to other
// variables resolve where `data-theme` is set, each component variable is used only by its component, and
// themes change only variables.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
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
const exampleCss = readFileSync(new URL('src/catalog/example-theme.css', import.meta.url), 'utf8');

/** The candidate design directions: the `data-theme` names that src/catalog/directions.css must define. */
const DIRECTIONS = ['signal', 'warm'];

/** Collapses whitespace, e.g. in a selector list written over several lines. */
const oneLine = (text) => text.replace(/\s+/g, ' ').trim();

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

const [[, defaultBlock], ...otherBlocks] = colorBlocks(css);
/** A theme block names its theme, `[data-theme='…']`; any other override (`prefers-contrast`) has no name. */
const isThemeBlock = (header) => header.includes('[data-theme=');
const overrideBlocks = otherBlocks.filter(([header]) => !isThemeBlock(header));
const productThemeBlocks = otherBlocks.filter(([header]) => isThemeBlock(header));
const defaults = parseColorTokens(defaultBlock);

const directionBlocks = colorBlocks(directionsCss);
// `round-buttons` declares no colours, so only `example` is a colour block here.
const exampleBlocks = colorBlocks(exampleCss);

/**
 * The default theme, every override block of styles.css on top of it (`prefers-contrast`), every theme block of
 * styles.css, every design direction and the example theme, each also with every styles.css override on top:
 * the unlayered `prefers-contrast` block wins over them, as they sit in `@layer theme`. As `[label, tokens]`.
 */
const themes = [
  ['default', defaults],
  ...overrideBlocks.map(([header, body]) => [
    oneLine(header),
    { ...defaults, ...parseColorTokens(body) },
  ]),
  ...[...productThemeBlocks, ...directionBlocks, ...exampleBlocks].flatMap(([header, body]) => {
    const direction = { ...defaults, ...parseColorTokens(body) };
    return [
      [oneLine(header), direction],
      ...overrideBlocks.map(([overrideHeader, overrideBody]) => [
        `${oneLine(header)} + ${oneLine(overrideHeader)}`,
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
    themes.some(([label]) => label === ':root, [data-theme]'),
    'the prefers-contrast block',
  );
});

test('finds every design direction in src/catalog/directions.css', () => {
  assert.deepEqual(
    directionBlocks.map(([header]) => header),
    DIRECTIONS.map((name) => `:root[data-theme='${name}']`),
  );
});

test('finds the example theme in src/catalog/example-theme.css', () => {
  assert.deepEqual(
    exampleBlocks.map(([header]) => oneLine(header)),
    [":root[data-theme='example'], [data-theme='example']"],
  );
});

for (const [file, source] of [
  ['src/styles.css', css],
  ['src/catalog/directions.css', directionsCss],
  ['src/catalog/example-theme.css', exampleCss],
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

// ---- Structure: shared tokens and component variables (src/styles.css, "@theme inline" and the rule after it).

/** Innermost `{…}` blocks of a stylesheet without comments, as `[header, body]` (header on one line). */
function blocks(source) {
  const withoutComments = source.replace(/\/\*[\s\S]*?\*\//g, '');
  return [...withoutComments.matchAll(/([^{};]*)\{([^{}]*)\}/g)].map((m) => [oneLine(m[1]), m[2]]);
}

/** The `--name: value` declarations of a block body, as `[name, value]`. */
const declarations = (body) =>
  [...body.matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)].map((m) => [m[1], oneLine(m[2])]);

const cssBlocks = blocks(css);
/** The declarations of the single block of styles.css whose header is `header`. */
function block(header) {
  const found = cssBlocks.filter(([h]) => h === header);
  assert.equal(found.length, 1, `one "${header}" block in src/styles.css`);
  return declarations(found[0][1]);
}

const ALIAS_RULE = ':where(:root, [data-theme])';
const aliases = block(ALIAS_RULE);
const rootValues = cssBlocks
  .filter(([h]) => h === ':root')
  .flatMap(([, body]) => declarations(body));

test('the @theme block holds raw values only: a var() there would resolve on :root, out of reach of data-theme', () => {
  const withVar = block('@theme').filter(([, value]) => value.includes('var('));
  assert.deepEqual(withVar, []);
});

test('every @theme inline entry is exactly var(--x), for a variable on :root or in the alias rule', () => {
  const declared = new Set([...aliases, ...rootValues].map(([name]) => name));
  const failures = block('@theme inline')
    .filter(([, value]) => {
      const target = /^var\((--[a-z0-9-]+)\)$/.exec(value)?.[1];
      return target === undefined || !declared.has(target);
    })
    .map(([name, value]) => `${name}: ${value}`);
  assert.deepEqual(failures, []);
});

test('every variable that refers to another one is declared in the alias rule, so it resolves on a subtree theme', () => {
  const outside = cssBlocks
    .filter(([header]) => !header.startsWith('@theme') && header !== ALIAS_RULE)
    // A theme block is declared where `data-theme` is set, so its references resolve there.
    .filter(([header]) => !isThemeBlock(header))
    .flatMap(([header, body]) => declarations(body).map(([name, value]) => [header, name, value]))
    .filter(([, , value]) => value.includes('var('))
    .map(([header, name]) => `${header} ${name}`);
  assert.deepEqual(outside, []);
  assert.ok(aliases.length > 0, `the "${ALIAS_RULE}" rule declares the aliases`);
});

test('the prefers-contrast override applies on :root and on every subtree theme', () => {
  assert.deepEqual(
    overrideBlocks.map(([header]) => oneLine(header)),
    [':root, [data-theme]'],
  );
});

test('one base radius: --corner-sm and --corner-lg are derived from --corner-md', () => {
  const values = Object.fromEntries(aliases);
  assert.match(values['--corner-sm'], /^calc\(var\(--corner-md\) \* [\d.]+\)$/);
  assert.match(values['--corner-lg'], /^calc\(var\(--corner-md\) \* [\d.]+\)$/);
  assert.ok(rootValues.some(([name]) => name === '--corner-md'));
});

/** Source files that render UI (no specs, no lint fixtures), relative to src/. */
const sourceFiles = readdirSync(new URL('src', import.meta.url), { recursive: true })
  .filter((file) => /\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file))
  .filter((file) => !file.startsWith('lint-fixtures') && !file.startsWith('test/'))
  .map((file) => [file, readFileSync(new URL(`src/${file}`, import.meta.url), 'utf8')]);

/** The one file that styles each kind of component with its component variables. */
const OWNERS = {
  button: 'components/Button/Button.tsx',
  input: 'components/Field/FieldParts.tsx',
  card: 'components/Card/Card.tsx',
  dialog: 'components/Dialog/Dialog.tsx',
  popover: 'components/Select/Select.tsx',
  alert: 'components/Alert/Alert.tsx',
  toast: 'components/Toast/Toast.tsx',
  pill: 'components/Pill/Pill.tsx',
};

test('every component variable belongs to a component of the owner list', () => {
  const unknown = aliases
    .map(([name]) => name)
    .filter((name) => !name.startsWith('--corner-'))
    .filter((name) => !Object.keys(OWNERS).some((kind) => name.startsWith(`--${kind}-`)));
  assert.deepEqual(unknown, []);
});

test('every component variable is mapped to a utility in @theme inline', () => {
  const mapped = new Set(block('@theme inline').map(([, value]) => value));
  const unmapped = aliases
    .map(([name]) => name)
    .filter((name) => !name.startsWith('--corner-') && !mapped.has(`var(${name})`));
  assert.deepEqual(unmapped, []);
});

for (const [kind, owner] of Object.entries(OWNERS)) {
  test(`the ${kind} variables are used by ${owner} and by no other file`, () => {
    const utility = new RegExp(
      // With any side or corner segment, e.g. `rounded-t-card`, `rounded-tl-input`, `border-b-card`.
      `(?<![\\w-])(?:rounded(?:-[trblse]{1,2})?|border(?:-[xytrblse])?|shadow|min-h|min-w|p[xytrblse]?)-${kind}(?:-hover)?(?![\\w-])`,
    );
    const users = sourceFiles.filter(([, source]) => utility.test(source)).map(([file]) => file);
    assert.deepEqual(users, [owner]);
  });
}

test('every button is the catalog Button: React Aria Button is imported only by Button and two documented triggers', () => {
  const importsAriaButton =
    /import\s*(?:type\s*)?\{[^}]*\bButton\b[^}]*\}\s*from\s*'react-aria-components'/;
  const users = sourceFiles
    .filter(([, source]) => importsAriaButton.test(source))
    .map(([file]) => file)
    .sort();
  // Select: the trigger has the field look. Disclosure: the heading trigger keeps the disclosure look.
  assert.deepEqual(users, [
    'components/Button/Button.tsx',
    'components/Disclosure/Disclosure.tsx',
    'components/Select/Select.tsx',
  ]);
});

test('the example themes change CSS variables only', () => {
  const bodies = blocks(exampleCss).map(([, body]) => body);
  const statements = bodies.flatMap((body) => body.split(';').map((part) => part.trim()));
  assert.deepEqual(
    statements.filter((part) => part !== '' && !part.startsWith('--')),
    [],
  );
  assert.equal(bodies.length, 2, 'example and round-buttons');
});

test('no component refers to a catalog theme', () => {
  const named =
    /data-theme=['"]?(?:signal|warm|example|round-buttons)\b|example-theme|directions\.css/;
  const users = sourceFiles
    .filter(([file]) => file.startsWith('components/'))
    .filter(([, source]) => named.test(source))
    .map(([file]) => file);
  assert.deepEqual(users, []);
});

/** A `Npx` or `Nrem` length in px (1rem = 16px), or undefined for anything else. */
function lengthPx(value) {
  const m = /^([\d.]+)(px|rem)$/.exec(value);
  return m ? Number(m[1]) * (m[2] === 'rem' ? 16 : 1) : undefined;
}

const themeDeclarations = [
  ['src/styles.css', css],
  ['src/catalog/directions.css', directionsCss],
  ['src/catalog/example-theme.css', exampleCss],
].flatMap(([file, source]) =>
  blocks(source)
    .filter(([header]) => isThemeBlock(header))
    .flatMap(([header, body]) =>
      declarations(body).map(([name, value]) => [`${file} ${header}`, name, value]),
    ),
);

test('themes override only variables that exist, never the Tailwind keys that point at them', () => {
  // `--spacing` is Tailwind's own variable, kept by our theme (src/styles.css).
  const known = new Set([
    '--spacing',
    ...[...block('@theme'), ...rootValues, ...aliases].map(([name]) => name),
  ]);
  const unknown = themeDeclarations
    .filter(([, name]) => !known.has(name))
    .map(([where, name]) => `${where} ${name}`);
  assert.deepEqual(unknown, []);
});

// Unlayered, a theme would beat the `prefers-contrast` block and take the stronger contrast away.
test('every theme block sits in @layer theme, so the prefers-contrast block wins over it', () => {
  for (const [file, source] of [
    ['src/styles.css', css],
    ['src/catalog/directions.css', directionsCss],
    ['src/catalog/example-theme.css', exampleCss],
  ]) {
    const unlayered = source
      .replace(/\/\*[\s\S]*?\*\//g, '')
      .replace(/@layer theme\s*\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, '');
    assert.ok(!unlayered.includes('[data-theme='), file);
  }
});

test('defaults: border widths are 1px and control heights are calc(var(--spacing) * 11), the 44 px target', () => {
  for (const [name, value] of aliases.filter(([n]) => n.endsWith('-border-width'))) {
    assert.equal(value, '1px', name);
  }
  for (const [name, value] of aliases.filter(([n]) => n.endsWith('-height'))) {
    assert.equal(value, 'calc(var(--spacing) * 11)', name);
  }
});

// A theme may not drop a border to 0: forced-colours mode removes shadows, so a border keeps the edge.
test('in every theme, component border widths are lengths of at least 1px', () => {
  const failures = themeDeclarations
    .filter(([, name]) => name.endsWith('-border-width'))
    .filter(([, , value]) => !((lengthPx(value) ?? 0) >= 1))
    .map(([where, name, value]) => `${where} ${name}: ${value}`);
  assert.deepEqual(failures, []);
});

// 2.75rem (44 px) is this project's target size (docs/process/ui.md), above WCAG 2.5.8's 24 px minimum.
// In rem, so that targets and their padding grow with the user's text size.
test("in every theme, control heights are at least 2.75rem (the project's 44 px target size) and, like paddings, in rem", () => {
  const failures = themeDeclarations
    .filter(([, name]) => /-(?:height|padding-x)$/.test(name))
    .filter(([, name, value]) => {
      const minimum = name.endsWith('-height') ? 44 : 0;
      return !(value.endsWith('rem') && (lengthPx(value) ?? -1) >= minimum);
    })
    .map(([where, name, value]) => `${where} ${name}: ${value}`);
  assert.deepEqual(failures, []);
});
