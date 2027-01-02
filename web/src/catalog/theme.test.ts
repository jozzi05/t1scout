import { describe, expect, test } from 'vitest';

import { parseCatalogTheme, withCatalogTheme } from './theme';

describe('parseCatalogTheme', () => {
  test.each([
    ['?theme=calm', 'calm'],
    ['?theme=signal', 'signal'],
    ['?theme=warm', 'warm'],
    ['?theme=example', 'example'],
    ['?theme=round-buttons', 'round-buttons'],
    ['?other=1&theme=warm', 'warm'],
    ['', 'calm'],
    ['?theme=', 'calm'],
    ['?theme=unknown', 'calm'],
    ['?theme=Signal', 'calm'],
  ])('%j is %s', (search, expected) => {
    expect(parseCatalogTheme(search)).toBe(expected);
  });
});

describe('withCatalogTheme', () => {
  test('the default direction adds nothing to the path', () => {
    expect(withCatalogTheme('/dev/components/report-screen/default', 'calm')).toBe(
      '/dev/components/report-screen/default',
    );
  });

  test('another direction is carried as ?theme=', () => {
    expect(withCatalogTheme('/dev/components/report-screen/default', 'signal')).toBe(
      '/dev/components/report-screen/default?theme=signal',
    );
  });
});
