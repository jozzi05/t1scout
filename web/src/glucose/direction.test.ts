import { describe, expect, test } from 'vitest';

import { normalizeDirection } from './direction';

describe('normalizeDirection', () => {
  test.each([
    ['NONE', 'NONE'],
    ['TripleUp', 'TripleUp'],
    ['DoubleUp', 'DoubleUp'],
    ['SingleUp', 'SingleUp'],
    ['FortyFiveUp', 'FortyFiveUp'],
    ['Flat', 'Flat'],
    ['FortyFiveDown', 'FortyFiveDown'],
    ['SingleDown', 'SingleDown'],
    ['DoubleDown', 'DoubleDown'],
    ['TripleDown', 'TripleDown'],
    ['NOT COMPUTABLE', 'NOT COMPUTABLE'],
    ['RATE OUT OF RANGE', 'RATE OUT OF RANGE'],
  ])('preserves canonical direction %j', (input, expected) => {
    expect(normalizeDirection(input)).toBe(expected);
  });

  test.each([
    ['Up', 'SingleUp'],
    ['Down', 'SingleDown'],
    ['SlideUp', 'FortyFiveUp'],
    ['SlightUp', 'FortyFiveUp'],
    ['SlideDown', 'FortyFiveDown'],
    ['SlightDown', 'FortyFiveDown'],
    ['fortyfive_up', 'FortyFiveUp'],
    ['forty-five-down', 'FortyFiveDown'],
    [' flat ', 'Flat'],
    ['double_up', 'DoubleUp'],
    ['triple down', 'TripleDown'],
    ['not_computable', 'NOT COMPUTABLE'],
    ['rate-out-of-range', 'RATE OUT OF RANGE'],
  ])('normalises alias/variant %j to %j', (input, expected) => {
    expect(normalizeDirection(input)).toBe(expected);
  });

  test.each(['unknown', '', '   ', null, undefined, 'toString', 'constructor'])(
    'maps %j to NONE',
    (input) => {
      expect(normalizeDirection(input)).toBe('NONE');
    },
  );
});
