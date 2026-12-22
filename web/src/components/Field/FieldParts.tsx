import { FieldError, Label, Text, type ValidationResult } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

export const fieldWrapperClasses = 'flex w-full flex-col gap-1.5';

export const inputSurfaceClasses =
  'min-h-11 w-full rounded-md border border-border bg-surface-raised px-3 text-base text-on-surface data-disabled:cursor-not-allowed data-disabled:bg-surface data-disabled:text-muted data-invalid:border-2 data-invalid:border-danger data-readonly:bg-surface';

export const choiceRowBaseClasses =
  'inline-flex min-h-11 w-fit cursor-pointer items-start gap-3 py-2.5 select-none data-disabled:cursor-not-allowed';

export const choiceIndicatorBaseClasses =
  'flex size-6 shrink-0 items-center justify-center border border-border bg-surface-raised text-on-primary';

export const choiceMetaIndentClasses = 'pl-9 empty:hidden';

export const labelClasses = 'text-sm font-medium text-on-surface';
const requiredMarkClasses = 'text-sm font-normal text-muted';
const descriptionClasses = 'text-sm text-muted';
const errorClasses = 'inline-flex items-start gap-1.5 text-sm text-danger';
const errorIconClasses = 'mt-0.5 size-4 shrink-0';

export interface RequiredMarkProps {
  /**
   * When true, keeps the required word visible to assistive technology so button-based fields
   * without native `required` announce it as part of their accessible name.
   */
  isAnnounced?: boolean;
}

/**
 * Required mark shared by `FieldLabel` and `Checkbox`. Hidden from assistive technology by default
 * so native inputs keep their label as their accessible name.
 */
export function RequiredMark({ isAnnounced = false }: RequiredMarkProps) {
  const { t } = useTranslation();

  return (
    <span {...(!isAnnounced ? { 'aria-hidden': true } : {})} className={requiredMarkClasses}>
      {' '}
      {t('field.requiredMark')}
    </span>
  );
}

export interface FieldLabelProps {
  label: string;
  isRequired?: boolean;
  announceRequired?: boolean;
  'data-testid'?: string;
}

/**
 * Visible field label shared by `TextField`, `NumberField`, `Select` and `RadioGroup`.
 */
export function FieldLabel({
  label,
  isRequired,
  announceRequired,
  'data-testid': testId = 'field-label',
}: FieldLabelProps) {
  return (
    <Label data-testid={testId} className={labelClasses}>
      {label}
      {isRequired && <RequiredMark {...(announceRequired ? { isAnnounced: true } : {})} />}
    </Label>
  );
}

export interface FieldDescriptionProps {
  description: string;
  'data-testid'?: string;
}

export function FieldDescription({
  description,
  'data-testid': testId = 'field-description',
}: FieldDescriptionProps) {
  return (
    <Text slot="description" data-testid={testId} className={descriptionClasses}>
      {description}
    </Text>
  );
}

export interface FieldErrorTextProps {
  resolveMessage: (validation: ValidationResult) => string;
  'data-testid'?: string;
}

export function FieldErrorText({
  resolveMessage,
  'data-testid': testId = 'field-error',
}: FieldErrorTextProps) {
  return (
    <FieldError data-testid={testId} className={errorClasses}>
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
