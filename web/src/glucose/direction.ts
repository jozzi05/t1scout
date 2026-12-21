/**
 * Port of Nightscout `lib/direction-normalizer.js:3-31` (commit `c6a0d8e`, v15.0.9).
 */

export type Direction =
  | 'NONE'
  | 'TripleUp'
  | 'DoubleUp'
  | 'SingleUp'
  | 'FortyFiveUp'
  | 'Flat'
  | 'FortyFiveDown'
  | 'SingleDown'
  | 'DoubleDown'
  | 'TripleDown'
  | 'NOT COMPUTABLE'
  | 'RATE OUT OF RANGE';

const DIRECTION_MAP = new Map<string, Direction>([
  ['none', 'NONE'],
  ['tripleup', 'TripleUp'],
  ['doubleup', 'DoubleUp'],
  ['singleup', 'SingleUp'],
  ['up', 'SingleUp'],
  ['fortyfiveup', 'FortyFiveUp'],
  ['slideup', 'FortyFiveUp'],
  ['slightup', 'FortyFiveUp'],
  ['flat', 'Flat'],
  ['fortyfivedown', 'FortyFiveDown'],
  ['slidedown', 'FortyFiveDown'],
  ['slightdown', 'FortyFiveDown'],
  ['singledown', 'SingleDown'],
  ['down', 'SingleDown'],
  ['doubledown', 'DoubleDown'],
  ['tripledown', 'TripleDown'],
  ['notcomputable', 'NOT COMPUTABLE'],
  ['rateoutofrange', 'RATE OUT OF RANGE'],
]);

/**
 * Normalises a raw direction string case-insensitively, ignoring spaces, `_` and `-`.
 * Unknown, empty, null or undefined values map to `'NONE'`.
 */
export function normalizeDirection(input: string | null | undefined): Direction {
  if (!input) {
    return 'NONE';
  }
  const key = input
    .trim()
    .toLowerCase()
    .replace(/[\s_-]+/g, '');
  return DIRECTION_MAP.get(key) ?? 'NONE';
}
