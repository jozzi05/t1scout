import { describe, expect, test } from 'vitest';

import { textContainsUnitSymbol } from './unitSymbol';

describe('textContainsUnitSymbol', () => {
  test('"{{value}} j." matches "j."', () => {
    expect(textContainsUnitSymbol('{{value}} j.', 'j.', false)).toBe(true);
  });

  test('"5 g" matches "g"', () => {
    expect(textContainsUnitSymbol('5 g', 'g', false)).toBe(true);
  });

  test('"5g" matches "g"', () => {
    expect(textContainsUnitSymbol('5g', 'g', false)).toBe(true);
  });

  test('nothing matches inside "gram"', () => {
    expect(textContainsUnitSymbol('gram', 'g', false)).toBe(false);
  });

  test('nothing matches inside "mg/dLx"', () => {
    expect(textContainsUnitSymbol('mg/dLx', 'mg/dL', true)).toBe(false);
  });

  test('"mg/dl" matches "mg/dL" in case-insensitive mode', () => {
    expect(textContainsUnitSymbol('mg/dl', 'mg/dL', true)).toBe(true);
  });

  test('"u" does not match "U" in case-sensitive mode', () => {
    expect(textContainsUnitSymbol('u', 'U', false)).toBe(false);
  });

  test('"5 jx" does not match "j."', () => {
    expect(textContainsUnitSymbol('5 jx', 'j.', false)).toBe(false);
  });
});
