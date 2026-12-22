// Finds Tailwind arbitrary-value, arbitrary-property, variable-shorthand and bracket-variant
// class tokens in built CSS without stripping blocks (production CSS is minified and nested).

const CLASS_TOKEN_PATTERN = /\.(?:[\w-]|\\.)+/g;

/**
 * Return unique class selector tokens containing an escaped `[` or `(`.
 *
 * @param {string} css
 * @returns {string[]}
 */
export function findArbitraryClasses(css) {
  const offenders = new Set();
  for (const [token] of css.matchAll(CLASS_TOKEN_PATTERN)) {
    if (token.includes('\\[') || token.includes('\\(')) {
      offenders.add(token);
    }
  }
  return [...offenders];
}
