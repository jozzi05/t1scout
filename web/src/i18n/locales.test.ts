import { describe, expect, test } from 'vitest';

import { languages, resources } from '.';

/** All leaves of a nested translation object as `[dotted.key, value]`, e.g. `['app.tagline', '…']`. */
function leaves(value: unknown, prefix = ''): [string, unknown][] {
  if (typeof value !== 'object' || value === null) return [[prefix, value]];
  return Object.entries(value).flatMap(([key, child]) =>
    leaves(child, prefix ? `${prefix}.${key}` : key),
  );
}

const keysOf = (lng: (typeof languages)[number]) =>
  leaves(resources[lng].translation)
    .map(([key]) => key)
    .sort();

describe('translations', () => {
  test('leaves flattens nested keys', () => {
    expect(leaves({ a: { b: 'x', c: 'y' }, d: 'z' })).toEqual([
      ['a.b', 'x'],
      ['a.c', 'y'],
      ['d', 'z'],
    ]);
  });

  test.each(languages.filter((lng) => lng !== 'en'))(
    '%s has exactly the same keys as en',
    (lng) => {
      expect(keysOf(lng)).toEqual(keysOf('en'));
    },
  );

  test.each(languages)('%s values are non-empty strings', (lng) => {
    for (const [key, value] of leaves(resources[lng].translation)) {
      expect(typeof value === 'string' && value.trim() !== '', `${lng}: ${key}`).toBe(true);
    }
  });
});
