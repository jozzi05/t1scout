import type { TFunction } from 'i18next';
import type { ValidationResult } from 'react-aria-components';

export interface FieldErrorMessageOptions {
  validation: ValidationResult;
  t: TFunction;
  /** True when the caller supplied `validate` or `validationErrors`. */
  hasCallerValidation?: boolean;
  type?: string;
  minLength?: number;
  maxLength?: number;
  minValue?: number;
  maxValue?: number;
  step?: number;
  unit?: string;
  formatNumber?: (value: number) => string;
}

/** True when a `<Form validationErrors>` map contains a non-empty entry for `name`. */
export function hasFormValidationError(
  validationErrors: Record<string, string | string[]>,
  name: string | undefined,
): boolean {
  if (name === undefined || !Object.hasOwn(validationErrors, name)) return false;
  const entry = validationErrors[name];
  if (Array.isArray(entry)) return entry.some((msg) => msg.length > 0);
  return typeof entry === 'string' && entry.length > 0;
}

function formatLimit(
  value: number | undefined,
  t: TFunction,
  unit: string | undefined,
  formatNumber: ((value: number) => string) | undefined,
): string {
  if (value === undefined) return '';
  const formatted = formatNumber ? formatNumber(value) : String(value);
  return unit ? t('field.valueWithUnit', { value: formatted, unit }) : formatted;
}

/**
 * Maps browser/React Aria validity flags to translated app messages so native validation never
 * leaks browser-locale text. Precedence:
 * valueMissing > typeMismatch > tooShort > tooLong > patternMismatch >
 * rangeUnderflow > rangeOverflow > stepMismatch > badInput > caller message > generic invalid.
 */
export function fieldErrorMessage({
  validation,
  t,
  hasCallerValidation = false,
  type,
  minLength,
  maxLength,
  minValue,
  maxValue,
  step,
  unit,
  formatNumber,
}: FieldErrorMessageOptions): string {
  const { validationDetails: details, validationErrors } = validation;

  if (details.valueMissing) return t('field.error.required');
  if (details.typeMismatch) {
    if (type === 'email') return t('field.error.typeMismatchEmail');
    if (type === 'url') return t('field.error.typeMismatchUrl');
    return t('field.error.invalid');
  }
  if (details.tooShort) {
    return t('field.error.tooShort', { count: minLength ?? 0 });
  }
  if (details.tooLong) {
    return t('field.error.tooLong', { count: maxLength ?? 0 });
  }
  if (details.patternMismatch) return t('field.error.patternMismatch');
  if (details.rangeUnderflow) {
    return t('field.error.rangeUnderflow', {
      min: formatLimit(minValue, t, unit, formatNumber),
    });
  }
  if (details.rangeOverflow) {
    return t('field.error.rangeOverflow', {
      max: formatLimit(maxValue, t, unit, formatNumber),
    });
  }
  if (details.stepMismatch) {
    if (step !== undefined) {
      return t('field.error.stepMismatch', {
        step: formatLimit(step, t, unit, formatNumber),
      });
    }
    return t('field.error.invalid');
  }
  if (details.badInput) return t('field.error.badInput');

  if (hasCallerValidation && validationErrors.length > 0) {
    const first = validationErrors[0];
    if (first) return first;
  }

  return t('field.error.invalid');
}
