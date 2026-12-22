import { describe, expect, test } from 'vitest';

import { matchCatalogRoute } from './route';

describe('matchCatalogRoute', () => {
  test.each([
    ['/dev/components', { kind: 'index' }],
    ['/dev/components/', { kind: 'index' }],
    [
      '/dev/components/button/default',
      { kind: 'preview', entrySlug: 'button', stateId: 'default' },
    ],
    [
      '/dev/components/time-in-range/with-nav/',
      { kind: 'preview', entrySlug: 'time-in-range', stateId: 'with-nav' },
    ],
    ['/dev/components/button', null],
    ['/dev/components/button/', null],
    ['/dev/components/button/default/extra', null],
    ['/dev/components/foo.bar/default', null],
    ['/dev/components//default', null],
    ['/dev/components/Button/default', null],
    ['/dev/components/button/default//', null],
    ['/dev/componentsx', null],
    ['/dev/components-x/button/default', null],
    ['/DEV/components', null],
    ['/', null],
  ] as const)('matches %j as %j', (pathname, expected) => {
    expect(matchCatalogRoute(pathname)).toEqual(expected);
  });
});
