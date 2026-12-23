// Colour tokens of the theme (src/styles.css) and OKLCH colour maths, shared by the theme test
// (theme.test.js), the web app manifest plugin (pwa/plugin.ts) and the icon generator (pwa/icons.js).
// Types: oklch.d.ts.

const OKLCH = String.raw`oklch\(\s*([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+))?\s*\)`;
const TOKEN = new RegExp(
  String.raw`--color-([a-z-]+):\s*light-dark\(\s*${OKLCH}\s*,\s*${OKLCH}\s*\)`,
  'g',
);

/** Matches every `--color-<name>: light-dark(oklch(), oklch())` declaration (global regex). */
export const COLOR_TOKEN = TOKEN;

/** `{ name: { light: [L, C, h], dark: [L, C, h] } }` for every `--color-<name>: light-dark(oklch(), oklch())`. */
export function parseColorTokens(source) {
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
export function colorBlocks(source) {
  const withoutComments = source.replace(/\/\*[\s\S]*?\*\//g, '');
  return [...withoutComments.matchAll(/([^{};]*)\{([^{}]*--color-[a-z-]+:[^{}]*)\}/g)].map((m) => [
    m[1].trim(),
    m[2],
  ]);
}

/** The default theme's colour tokens: the `@theme` block, without override blocks. */
export function defaultColorTokens(source) {
  const [first] = colorBlocks(source);
  return first ? parseColorTokens(first[1]) : {};
}

/** OKLCH to linear-light sRGB (https://bottosson.github.io/posts/oklab/). */
export function oklchToLinearSrgb([L, C, h]) {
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
export function linearSrgbToOklab([r, g, b]) {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

/** OKLCH to a lowercase `#rrggbb` sRGB hex colour (gamut-clipped). */
export function oklchToHex(color) {
  const channel = (linear) => {
    const c = Math.min(1, Math.max(0, linear));
    const encoded = c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055;
    return Math.round(encoded * 255)
      .toString(16)
      .padStart(2, '0');
  };
  return `#${oklchToLinearSrgb(color).map(channel).join('')}`;
}

/** The default theme's `--color-<name>` in the given scheme as `#rrggbb`; throws if it is missing. */
export function tokenHex(source, name, scheme) {
  const token = defaultColorTokens(source)[name];
  if (!token) throw new Error(`--color-${name} is not defined in the default theme`);
  return oklchToHex(token[scheme]);
}
