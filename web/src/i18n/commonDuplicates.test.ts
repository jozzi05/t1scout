import { describe, expect, test } from 'vitest';

import { resources } from '.';
import { commonDuplicateAllowlist, commonTextDuplicates } from './commonDuplicates';

const failingFixture = {
  common: { action: { save: 'Save' } },
  catalog: { sample: { save: 'Save' } },
};

const passingFixture = {
  common: { action: { save: 'Save' } },
  feature: { deleteReading: 'Delete reading' },
};

describe('commonTextDuplicates', () => {
  test('reports a non-common key that copies a common text', () => {
    expect(commonTextDuplicates(failingFixture, [])).toEqual([
      'catalog.sample.save duplicates common.action.save ("Save")',
    ]);
  });

  test('accepts a common key plus a specific feature text', () => {
    expect(commonTextDuplicates(passingFixture, [])).toEqual([]);
  });

  test('accepts two non-common keys that share a text', () => {
    expect(
      commonTextDuplicates(
        {
          nav: { dashboard: 'Dashboard' },
          pages: { dashboard: { title: 'Dashboard' } },
        },
        [],
      ),
    ).toEqual([]);
  });

  test('accepts an allowlisted duplicate with a reason', () => {
    expect(
      commonTextDuplicates(failingFixture, [
        { key: 'catalog.sample.save', reason: 'fixture exception' },
      ]),
    ).toEqual([]);
  });

  test('reports an unused allowlist entry', () => {
    expect(
      commonTextDuplicates(passingFixture, [
        { key: 'catalog.sample.save', reason: 'fixture exception' },
      ]),
    ).toEqual(['allowlist catalog.sample.save: unused']);
  });

  test('reports an allowlist entry with an empty or whitespace reason', () => {
    expect(
      commonTextDuplicates(failingFixture, [{ key: 'catalog.sample.save', reason: '  ' }]),
    ).toEqual(['allowlist catalog.sample.save: missing reason']);
  });

  test('reports a whitespace variant of a common text as a duplicate', () => {
    expect(
      commonTextDuplicates(
        {
          common: { action: { save: 'Save' } },
          catalog: { sample: { save: 'Save ' } },
        },
        [],
      ),
    ).toEqual(['catalog.sample.save duplicates common.action.save ("Save ")']);
  });

  test('reports an allowlist key listed twice', () => {
    expect(
      commonTextDuplicates(failingFixture, [
        { key: 'catalog.sample.save', reason: 'fixture exception' },
        { key: 'catalog.sample.save', reason: 'fixture exception' },
      ]),
    ).toEqual(['allowlist catalog.sample.save: listed twice']);
  });

  test('the English locale has no unallowlisted common duplicates', () => {
    expect(commonTextDuplicates(resources.en.translation, commonDuplicateAllowlist)).toEqual([]);
  });
});
