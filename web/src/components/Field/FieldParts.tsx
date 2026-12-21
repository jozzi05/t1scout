import { FieldError, Label, Text, type ValidationResult } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

export const fieldWrapperClasses = 'flex w-full flex-col gap-1.5';

const labelClasses = 'text-sm font-medium text-on-surface';
const requiredMarkClasses = 'text-sm font-normal text-muted';
const descriptionClasses = 'text-sm text-muted';
const errorClasses = 'inline-flex items-start gap-1.5 text-sm text-danger';
const errorIconClasses = 'mt-0.5 size-4 shrink-0';

export interface FieldLabelProps {
  label: string;
  isRequired?: boolean;
}

/**
 * Visible field label shared by `TextField` and `NumberField`. The required mark is hidden from
 * assistive technology so the accessible name stays equal to the label (native `required` is
 * announced by the browser/screen reader).
 */
export function FieldLabel({ label, isRequired }: FieldLabelProps) {
  const { t } = useTranslation();

  return (
    <Label data-testid="field-label" className={labelClasses}>
      {label}
      {isRequired && (
        <span aria-hidden="true" className={requiredMarkClasses}>
          {' '}
          {t('field.requiredMark')}
        </span>
      )}
    </Label>
  );
}

export interface FieldDescriptionProps {
  description: string;
}

export function FieldDescription({ description }: FieldDescriptionProps) {
  return (
    // eslint-disable-next-line i18next/no-literal-string -- React Aria slot identifier, not user-visible text.
    <Text slot="description" data-testid="field-description" className={descriptionClasses}>
      {description}
    </Text>
  );
}

export interface FieldErrorTextProps {
  resolveMessage: (validation: ValidationResult) => string;
}

export function FieldErrorText({ resolveMessage }: FieldErrorTextProps) {
  return (
    <FieldError data-testid="field-error" className={errorClasses}>
      {(validation) => (
        <>
          <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            fill="currentColor"
            className={errorIconClasses}
          >
            <path d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM7.25 4.75a.75.75 0 0 1 1.5 0v3.5a.75.75 0 0 1-1.5 0v-3.5ZM8 11.25a.9.9 0 1 1 0-1.8.9.9 0 0 1 0 1.8Z" />
          </svg>
          <span>{resolveMessage(validation)}</span>
        </>
      )}
    </FieldError>
  );
}
