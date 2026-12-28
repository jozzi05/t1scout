import type { ValidationResult } from 'react-aria-components';
import { describe, expect, test } from 'vitest';

import { createI18n } from '../../i18n';
import { fieldErrorMessage } from './fieldErrorMessage';

const i18n = createI18n('en');
const t = i18n.t.bind(i18n);

function makeValidation(
  overrides: Partial<ValidityState> = {},
  validationErrors: string[] = [],
): ValidationResult {
  return {
    isInvalid: true,
    validationErrors,
    validationDetails: {
      badInput: false,
      customError: false,
      patternMismatch: false,
      rangeOverflow: false,
      rangeUnderflow: false,
      stepMismatch: false,
      tooLong: false,
      tooShort: false,
      typeMismatch: false,
      valid: false,
      valueMissing: false,
      ...overrides,
    },
  };
}

describe('fieldErrorMessage', () => {
  test('maps every standard validity branch to translated text', () => {
    expect(fieldErrorMessage({ validation: makeValidation({ valueMissing: true }), t })).toBe(
      t('field.error.required'),
    );
    expect(
      fieldErrorMessage({ validation: makeValidation({ typeMismatch: true }), t, type: 'email' }),
    ).toBe(t('field.error.typeMismatchEmail'));
    expect(
      fieldErrorMessage({ validation: makeValidation({ typeMismatch: true }), t, type: 'url' }),
    ).toBe(t('field.error.typeMismatchUrl'));
    expect(
      fieldErrorMessage({ validation: makeValidation({ typeMismatch: true }), t, type: 'text' }),
    ).toBe(t('field.error.invalid'));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true }),
        t,
        minLength: 4,
      }),
    ).toBe(t('field.error.tooShort', { count: 4 }));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooLong: true }),
        t,
        maxLength: 10,
      }),
    ).toBe(t('field.error.tooLong', { count: 10 }));
    expect(fieldErrorMessage({ validation: makeValidation({ patternMismatch: true }), t })).toBe(
      t('field.error.patternMismatch'),
    );
    expect(
      fieldErrorMessage({
        validation: makeValidation({ rangeUnderflow: true }),
        t,
        minValue: 3.9,
        unit: t('common.unit.mmol'),
        formatNumber: (n) => new Intl.NumberFormat('en', { useGrouping: false }).format(n),
      }),
    ).toBe(
      t('field.error.rangeUnderflow', {
        min: t('field.valueWithUnit', { value: '3.9', unit: t('common.unit.mmol') }),
      }),
    );
    expect(
      fieldErrorMessage({
        validation: makeValidation({ rangeOverflow: true }),
        t,
        maxValue: 180,
        formatNumber: (n) => new Intl.NumberFormat('en', { useGrouping: false }).format(n),
      }),
    ).toBe(t('field.error.rangeOverflow', { max: '180' }));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ stepMismatch: true }),
        t,
        step: 0.1,
        unit: t('common.unit.mmol'),
        formatNumber: (n) => new Intl.NumberFormat('en', { useGrouping: false }).format(n),
      }),
    ).toBe(
      t('field.error.stepMismatch', {
        step: t('field.valueWithUnit', { value: '0.1', unit: t('common.unit.mmol') }),
      }),
    );
    expect(
      fieldErrorMessage({
        validation: makeValidation({ stepMismatch: true }),
        t,
        step: 1,
        formatNumber: (n) => new Intl.NumberFormat('en', { useGrouping: false }).format(n),
      }),
    ).toBe(t('field.error.stepMismatch', { step: '1' }));
    expect(fieldErrorMessage({ validation: makeValidation({ stepMismatch: true }), t })).toBe(
      t('field.error.invalid'),
    );
    expect(fieldErrorMessage({ validation: makeValidation({ badInput: true }), t })).toBe(
      t('field.error.badInput'),
    );
  });

  test('uses proper plural forms for tooShort and tooLong in en and pl', () => {
    const plI18n = createI18n('pl');
    const tPl = plI18n.t.bind(plI18n);

    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true }),
        t,
        minLength: 1,
      }),
    ).toBe('Enter at least 1 character.');
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true }),
        t,
        minLength: 4,
      }),
    ).toBe('Enter at least 4 characters.');
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooLong: true }),
        t,
        maxLength: 1,
      }),
    ).toBe('Enter at most 1 character.');

    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true }),
        t: tPl,
        minLength: 1,
      }),
    ).toBe('Wpisz co najmniej 1 znak.');
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true }),
        t: tPl,
        minLength: 3,
      }),
    ).toBe('Wpisz co najmniej 3 znaki.');
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true }),
        t: tPl,
        minLength: 5,
      }),
    ).toBe('Wpisz co najmniej 5 znaków.');
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooLong: true }),
        t: tPl,
        maxLength: 2,
      }),
    ).toBe('Wpisz co najwyżej 2 znaki.');
  });

  test('follows documented precedence and lets range beat customError', () => {
    expect(
      fieldErrorMessage({
        validation: makeValidation({ valueMissing: true, typeMismatch: true }),
        t,
        type: 'email',
      }),
    ).toBe(t('field.error.required'));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ typeMismatch: true, tooShort: true }),
        t,
        type: 'email',
        minLength: 3,
      }),
    ).toBe(t('field.error.typeMismatchEmail'));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooShort: true, tooLong: true }),
        t,
        minLength: 3,
        maxLength: 5,
      }),
    ).toBe(t('field.error.tooShort', { count: 3 }));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ tooLong: true, patternMismatch: true }),
        t,
        maxLength: 5,
      }),
    ).toBe(t('field.error.tooLong', { count: 5 }));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ patternMismatch: true, rangeUnderflow: true }),
        t,
        minValue: 1,
      }),
    ).toBe(t('field.error.patternMismatch'));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ rangeUnderflow: true, customError: true }, ['Caller error']),
        t,
        hasCallerValidation: true,
        minValue: 40,
        unit: t('common.unit.mgdl'),
        formatNumber: (n) => String(n),
      }),
    ).toBe(
      t('field.error.rangeUnderflow', {
        min: t('field.valueWithUnit', { value: '40', unit: t('common.unit.mgdl') }),
      }),
    );
    expect(
      fieldErrorMessage({
        validation: makeValidation({ rangeOverflow: true, stepMismatch: true }),
        t,
        maxValue: 400,
        step: 1,
      }),
    ).toBe(t('field.error.rangeOverflow', { max: '400' }));
    expect(
      fieldErrorMessage({
        validation: makeValidation({ stepMismatch: true, badInput: true }),
        t,
        step: 0.1,
      }),
    ).toBe(t('field.error.stepMismatch', { step: '0.1' }));
  });

  test('returns caller message only when caller provided validation', () => {
    const customValidation = makeValidation({ customError: true }, ['Custom failure']);

    expect(
      fieldErrorMessage({
        validation: customValidation,
        t,
        hasCallerValidation: true,
      }),
    ).toBe('Custom failure');

    expect(
      fieldErrorMessage({
        validation: customValidation,
        t,
        hasCallerValidation: false,
      }),
    ).toBe(t('field.error.invalid'));

    expect(
      fieldErrorMessage({
        validation: makeValidation({ customError: true }, []),
        t,
        hasCallerValidation: true,
      }),
    ).toBe(t('field.error.invalid'));
  });
});
