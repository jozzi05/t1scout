import { FieldError, Label, Text, type ValidationResult } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { Icon } from '../Icon/Icon';

export const fieldWrapperClasses = 'flex w-full flex-col gap-1.5';

export const labelClasses = 'text-sm font-medium text-on-surface';
const requiredMarkClasses = 'text-sm font-normal text-muted';
const descriptionClasses = 'text-sm text-muted';
const errorClasses = 'inline-flex items-start gap-1.5 text-sm text-danger';
const errorIconClasses = 'mt-0.5 inline-flex shrink-0';

/**
 * Hidden required mark shared by `FieldLabel` and `Checkbox`. Hidden from assistive technology so
 * the accessible name stays equal to the label (native `required` is announced by the browser).
 */
export function RequiredMark() {
  const { t } = useTranslation();

  return (
    <span aria-hidden="true" className={requiredMarkClasses}>
      {' '}
      {t('field.requiredMark')}
    </span>
  );
}

export interface FieldLabelProps {
  label: string;
  isRequired?: boolean;
}

/**
 * Visible field label shared by `TextField` and `NumberField`.
 */
export function FieldLabel({ label, isRequired }: FieldLabelProps) {
  return (
    <Label data-testid="field-label" className={labelClasses}>
      {label}
      {isRequired && <RequiredMark />}
    </Label>
  );
}

export interface FieldDescriptionProps {
  description: string;
}

export function FieldDescription({ description }: FieldDescriptionProps) {
  return (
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
          <span className={errorIconClasses}>
            <Icon name="circle-alert" />
          </span>
          <span>{resolveMessage(validation)}</span>
        </>
      )}
    </FieldError>
  );
}
