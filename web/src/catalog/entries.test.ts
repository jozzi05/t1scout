import { describe, expect, test } from 'vitest';

import { collectEntries, entries } from './entries';
import { toKebabCase, type CatalogEntry } from './entry';

function stubEntry(name: string, stateIds: string[] = ['default']): CatalogEntry {
  return {
    name,
    states: stateIds.map((id) => ({ id, render: () => null })),
  };
}

describe('toKebabCase', () => {
  test('converts single-word and multi-word component names to kebab-case', () => {
    expect(toKebabCase('Button')).toBe('button');
    expect(toKebabCase('TimeInRange')).toBe('time-in-range');
  });
});

describe('collectEntries', () => {
  test('returns an empty array for empty input', () => {
    expect(collectEntries({})).toEqual([]);
  });

  test('sorts entries by component name', () => {
    const result = collectEntries({
      '../components/TimeInRange/TimeInRange.catalog.tsx': stubEntry('TimeInRange', [
        'default',
        'no-data',
      ]),
      '../components/Button/Button.catalog.tsx': stubEntry('Button', ['default', 'disabled']),
    });

    expect(result.map((entry) => entry.name)).toEqual(['Button', 'TimeInRange']);
  });

  test('throws naming the file when entry name differs from the folder name', () => {
    const path = '../components/Button/Button.catalog.tsx';
    expect(() => collectEntries({ [path]: stubEntry('OtherName') })).toThrow(path);
  });

  test('throws naming the file when the path does not match the catalog layout', () => {
    const path = '../other/Button.catalog.tsx';
    expect(() => collectEntries({ [path]: stubEntry('Button') })).toThrow(path);
  });

  test('throws naming the file when the file name does not match its folder', () => {
    const path = '../components/Button/Alt.catalog.tsx';
    expect(() => collectEntries({ [path]: stubEntry('Button') })).toThrow(
      `Invalid catalog entry path "${path}"`,
    );
  });

  test('throws naming the file on duplicate state ids', () => {
    const path = '../components/Button/Button.catalog.tsx';
    expect(() => collectEntries({ [path]: stubEntry('Button', ['default', 'default']) })).toThrow(
      path,
    );
  });

  test.each(['Default', 'not_kebab', 'has space', '-leading', 'trailing-', 'double--dash', ''])(
    'throws naming the file on non-kebab state id %j',
    (invalidId) => {
      const path = '../components/Button/Button.catalog.tsx';
      expect(() => collectEntries({ [path]: stubEntry('Button', [invalidId]) })).toThrow(path);
    },
  );
});

describe('collectEntries with prototypes', () => {
  test('accepts a prototype screen under catalog/prototypes', () => {
    const result = collectEntries({
      './prototypes/GlucoseScreen/GlucoseScreen.catalog.tsx': stubEntry('GlucoseScreen'),
    });

    expect(result.map((entry) => entry.name)).toEqual(['GlucoseScreen']);
  });

  test('throws naming the file when a prototype sits in another folder', () => {
    const path = './screens/GlucoseScreen/GlucoseScreen.catalog.tsx';
    expect(() => collectEntries({ [path]: stubEntry('GlucoseScreen') })).toThrow(path);
  });

  test('throws naming the file when a prototype file name does not match its folder', () => {
    const path = './prototypes/GlucoseScreen/Other.catalog.tsx';
    expect(() => collectEntries({ [path]: stubEntry('GlucoseScreen') })).toThrow(path);
  });
});

describe('discovered catalog entries', () => {
  test('includes the four prototype screens, every state full-page', () => {
    const prototypes = entries.filter((entry) => entry.name.endsWith('Screen'));
    const states = prototypes.flatMap((entry) => entry.states);

    expect(prototypes.map((entry) => entry.name)).toEqual([
      'GlucoseScreen',
      'ReportScreen',
      'SettingsScreen',
      'TreatmentsScreen',
    ]);
    expect(states.filter((state) => state.fullPage !== true)).toEqual([]);
  });

  test('includes Badge, Button, Card and Pill with kebab-case state ids', () => {
    expect(entries.map((entry) => entry.name)).toEqual(
      expect.arrayContaining(['Badge', 'Button', 'Card', 'Pill']),
    );
    for (const entry of entries) {
      for (const state of entry.states) {
        expect(state.id).toMatch(/^[a-z0-9]+(-[a-z0-9]+)*$/);
      }
    }
  });
});
