import { describe, expect, test } from 'vitest';

import { languages, resources } from '.';
import { baseKeys, leaves, pluralProblems } from './plurals';
import { textContainsUnitSymbol } from './unitSymbol';

describe('translation checks', () => {
  test('leaves flattens nested keys', () => {
    expect(leaves({ a: { b: 'x', c: 'y' }, d: 'z' })).toEqual([
      ['a.b', 'x'],
      ['a.c', 'y'],
      ['d', 'z'],
    ]);
  });

  // Fixtures: English has two cardinal plural forms, Polish four (one, few, many, other).
  const en = { entries: { count_one: '{{count}} entry', count_other: '{{count}} entries' } };
  const pl = {
    entries: {
      count_one: '{{count}} wpis',
      count_few: '{{count}} wpisy',
      count_many: '{{count}} wpisów',
      count_other: '{{count}} wpisu',
    },
  };

  test('plural keys of different languages share one base key', () => {
    expect(baseKeys(en)).toEqual(['entries.count']);
    expect(baseKeys(pl)).toEqual(baseKeys(en));
  });

  test('accepts complete plural forms for each language', () => {
    expect(pluralProblems('en', en)).toEqual([]);
    expect(pluralProblems('pl', pl)).toEqual([]);
  });

  test('accepts _zero in any language', () => {
    expect(pluralProblems('en', { n_zero: 'none', n_one: 'one', n_other: 'many' })).toEqual([]);
  });

  test('reports a missing Polish category', () => {
    const withoutFew = Object.fromEntries(
      Object.entries(pl.entries).filter(([key]) => key !== 'count_few'),
    );
    expect(pluralProblems('pl', { entries: withoutFew })).toEqual([
      'pl: missing entries.count_few',
    ]);
  });

  test('reports a category the language does not have', () => {
    expect(pluralProblems('en', { entries: { ...en.entries, count_few: 'x' } })).toEqual([
      'en: unexpected entries.count_few',
    ]);
  });

  test('checks ordinal plurals separately', () => {
    expect(
      pluralProblems('en', {
        place_ordinal_one: '{{count}}st',
        place_ordinal_other: '{{count}}th',
      }),
    ).toEqual(['en: missing place_ordinal_few', 'en: missing place_ordinal_two']);
  });
});

describe('translations', () => {
  test.each(languages.filter((lng) => lng !== 'en'))('%s has the same keys as en', (lng) => {
    expect(baseKeys(resources[lng].translation)).toEqual(baseKeys(resources.en.translation));
  });

  test.each(languages)('%s has every plural category of its language', (lng) => {
    expect(pluralProblems(lng, resources[lng].translation)).toEqual([]);
  });

  test.each(languages)('%s values are non-empty strings', (lng) => {
    for (const [key, value] of leaves(resources[lng].translation)) {
      expect(typeof value === 'string' && value.trim() !== '', `${lng}: ${key}`).toBe(true);
    }
  });

  test.each(languages)('%s: each unit symbol appears under one key only', (lng) => {
    const texts = leaves(resources[lng].translation).map(
      ([key, value]) => [key, String(value)] as const,
    );
    const keysShowing = (unitKey: string, ignoreCase: boolean) => {
      const unit = texts.find(([key]) => key === unitKey)?.[1].trim() ?? unitKey;
      return texts
        .filter(([, value]) => textContainsUnitSymbol(value, unit, ignoreCase))
        .map(([key]) => key);
    };
    expect(keysShowing('common.unit.mgdl', true)).toEqual(['common.unit.mgdl']);
    expect(keysShowing('common.unit.mmol', true)).toEqual(['common.unit.mmol']);
    expect(keysShowing('common.unit.insulin', false)).toEqual(['common.unit.insulin']);
    expect(keysShowing('common.unit.carbs', false)).toEqual(['common.unit.carbs']);
  });
});
