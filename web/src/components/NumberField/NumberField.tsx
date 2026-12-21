import { useContext, useEffect, useId, useRef } from 'react';
import {
  FormValidationContext,
  Group,
  Input,
  NumberField as AriaNumberField,
  useLocale,
  type NumberFieldProps as AriaNumberFieldProps,
  type ValidationResult,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { fieldErrorMessage, hasFormValidationError } from '../Field/fieldErrorMessage';
import {
  FieldDescription,
  FieldErrorText,
  FieldLabel,
  fieldWrapperClasses,
} from '../Field/FieldParts';

export type NumberFieldProps = Omit<
  AriaNumberFieldProps,
  'className' | 'style' | 'children' | 'commitBehavior' | 'isWheelDisabled' | 'formatOptions'
> & {
  label: string;
  description?: string;
  unit?: string;
  errorMessage?: string | ((validation: ValidationResult) => string);
  'data-testid'?: string;
};

const INTERNAL_FORMAT_OPTIONS: Intl.NumberFormatOptions = { useGrouping: false };

const groupClasses =
  'flex min-h-11 w-full items-center gap-2 rounded-md border border-border bg-surface-raised px-3 text-base text-on-surface data-disabled:cursor-not-allowed data-disabled:bg-surface data-disabled:text-muted data-focus-visible:outline-2 data-focus-visible:outline-offset-2 data-focus-visible:outline-focus-ring data-invalid:border-2 data-invalid:border-danger data-readonly:bg-surface';

const inputClasses =
  'min-w-0 flex-1 bg-transparent py-2 text-base text-on-surface outline-none data-disabled:cursor-not-allowed data-disabled:text-muted';

const unitClasses = 'shrink-0 text-sm text-muted';

function getDecimalSeparator(locale: string): string {
  const parts = new Intl.NumberFormat(locale).formatToParts(1.1);
  return parts.find((part) => part.type === 'decimal')?.value ?? '.';
}

function replaceSelectionAndDispatch(
  input: HTMLInputElement,
  start: number,
  end: number,
  replacement: string,
): void {
  // Prefer execCommand so the browser keeps the native undo stack (Ctrl+Z).
  // Browsers may or may not fire beforeinput for execCommand; either way our handler ignores the
  // locale separator and RAC validates via beforeinput or onChange.
  input.setSelectionRange(start, end);
  // eslint-disable-next-line @typescript-eslint/no-deprecated -- No non-deprecated API inserts text while preserving native undo history.
  if (document.execCommand('insertText', false, replacement)) {
    return;
  }

  const nextValue = input.value.slice(0, start) + replacement + input.value.slice(end);
  const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
  if (descriptor?.set) {
    descriptor.set.call(input, nextValue);
  } else {
    input.value = nextValue;
  }
  const nextCaret = start + replacement.length;
  input.setSelectionRange(nextCaret, nextCaret);
  input.dispatchEvent(new Event('input', { bubbles: true }));
}

function normalisePastedText(
  text: string,
  remaining: string,
  decimalSeparator: string,
  otherSeparator: string,
): string | null {
  if (!text || !text.includes(otherSeparator)) return null;
  if (text.includes(decimalSeparator) || remaining.includes(decimalSeparator)) return null;
  if (text.split(otherSeparator).length !== 2) return null;
  return text.replace(otherSeparator, decimalSeparator);
}

/**
 * Numeric entry field built on React Aria `NumberField` with no stepper buttons, no scroll-wheel
 * changes, and `commitBehavior="validate"` so a typed value is never silently clamped or rounded.
 * Normalises the alternate decimal separator (`.` / `,`) on typing and paste when the field has
 * no separator yet.
 */
export function NumberField({
  label,
  description,
  unit,
  errorMessage,
  name,
  isRequired,
  minValue,
  maxValue,
  step,
  validate,
  'data-testid': testId = 'number-field',
  ...props
}: NumberFieldProps) {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const unitId = useId();
  const inputRef = useRef<HTMLInputElement>(null);
  const serverValidationErrors = useContext(FormValidationContext);
  const hasCallerValidation =
    validate !== undefined || hasFormValidationError(serverValidationErrors, name);

  useEffect(() => {
    const input = inputRef.current;
    if (!input) return;

    const decimalSeparator = getDecimalSeparator(locale);
    const otherSeparator = decimalSeparator === ',' ? '.' : ',';

    // Capture phase runs before React Aria's bubble-phase beforeinput validator and root-delegated
    // onPaste handler, so typing or pasting the alternate decimal separator inserts the locale
    // separator instead of being dropped or parsed as NaN.
    const handleBeforeInput = (event: InputEvent) => {
      const start = input.selectionStart ?? input.value.length;
      const end = input.selectionEnd ?? input.value.length;
      const remaining = input.value.slice(0, start) + input.value.slice(end);

      if (event.inputType === 'insertText') {
        if (event.data !== otherSeparator) return;
        if (remaining.includes(decimalSeparator)) return;

        event.preventDefault();
        event.stopImmediatePropagation();
        replaceSelectionAndDispatch(input, start, end, decimalSeparator);
        return;
      }

      if (event.inputType === 'insertFromPaste' || event.inputType === 'insertReplacementText') {
        const text = event.data ?? event.dataTransfer?.getData('text/plain');
        if (!text) return;
        const normalised = normalisePastedText(text, remaining, decimalSeparator, otherSeparator);
        if (normalised === null) return;

        event.preventDefault();
        event.stopImmediatePropagation();
        replaceSelectionAndDispatch(input, start, end, normalised);
      }
    };

    const handlePaste = (event: ClipboardEvent) => {
      const text = event.clipboardData?.getData('text/plain');
      if (!text) return;

      const start = input.selectionStart ?? input.value.length;
      const end = input.selectionEnd ?? input.value.length;
      const remaining = input.value.slice(0, start) + input.value.slice(end);
      const normalised = normalisePastedText(text, remaining, decimalSeparator, otherSeparator);
      if (normalised === null) return;

      event.preventDefault();
      event.stopImmediatePropagation();
      replaceSelectionAndDispatch(input, start, end, normalised);
    };

    input.addEventListener('beforeinput', handleBeforeInput, true);
    input.addEventListener('paste', handlePaste, true);
    return () => {
      input.removeEventListener('beforeinput', handleBeforeInput, true);
      input.removeEventListener('paste', handlePaste, true);
    };
  }, [locale]);

  const formatNumber = (value: number): string =>
    new Intl.NumberFormat(locale, INTERNAL_FORMAT_OPTIONS).format(value);

  const resolveError = (validation: ValidationResult): string => {
    if (typeof errorMessage === 'function') return errorMessage(validation);
    if (errorMessage !== undefined) return errorMessage;
    return fieldErrorMessage({
      validation,
      t,
      hasCallerValidation,
      ...(minValue !== undefined ? { minValue } : {}),
      ...(maxValue !== undefined ? { maxValue } : {}),
      ...(step !== undefined ? { step } : {}),
      ...(unit !== undefined ? { unit } : {}),
      formatNumber,
    });
  };

  return (
    <AriaNumberField
      {...props}
      {...(name !== undefined ? { name } : {})}
      {...(unit !== undefined ? { 'aria-labelledby': unitId } : {})}
      commitBehavior="validate"
      isWheelDisabled
      formatOptions={INTERNAL_FORMAT_OPTIONS}
      {...(isRequired !== undefined ? { isRequired } : {})}
      {...(minValue !== undefined ? { minValue } : {})}
      {...(maxValue !== undefined ? { maxValue } : {})}
      {...(step !== undefined ? { step } : {})}
      {...(validate !== undefined ? { validate } : {})}
      data-testid={testId}
      className={fieldWrapperClasses}
    >
      <FieldLabel label={label} {...(isRequired !== undefined ? { isRequired } : {})} />
      <Group className={groupClasses}>
        <Input ref={inputRef} data-testid="number-field-input" className={inputClasses} />
        {unit !== undefined && (
          <span id={unitId} data-testid="number-field-unit" className={unitClasses}>
            {unit}
          </span>
        )}
      </Group>
      {description !== undefined && <FieldDescription description={description} />}
      <FieldErrorText resolveMessage={resolveError} />
    </AriaNumberField>
  );
}
