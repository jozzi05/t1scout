import { useContext } from 'react';
import {
  CheckboxButton,
  CheckboxField,
  FormValidationContext,
  type CheckboxFieldProps as AriaCheckboxFieldProps,
  type ValidationResult,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { fieldErrorMessage, hasFormValidationError } from '../Field/fieldErrorMessage';
import {
  FieldDescription,
  FieldErrorText,
  fieldWrapperClasses,
  labelClasses,
  RequiredMark,
} from '../Field/FieldParts';
import { Icon } from '../Icon/Icon';

export type CheckboxProps = Omit<
  AriaCheckboxFieldProps,
  'className' | 'style' | 'children' | 'isReadOnly' | 'isIndeterminate' | 'inputRef'
> & {
  label: string;
  description?: string;
  errorMessage?: string | ((validation: ValidationResult) => string);
  'data-testid'?: string;
};

const controlClasses =
  'group/checkbox inline-flex min-h-11 w-fit cursor-pointer items-start gap-3 py-2.5 select-none data-disabled:cursor-not-allowed';

const boxClasses =
  'flex size-6 shrink-0 items-center justify-center rounded-sm border border-border bg-surface-raised text-on-primary group-data-selected/checkbox:border-primary group-data-selected/checkbox:bg-primary group-data-invalid/checkbox:border-2 group-data-invalid/checkbox:border-danger group-data-invalid/checkbox:group-data-selected/checkbox:border-danger group-data-disabled/checkbox:border-border group-data-disabled/checkbox:bg-surface group-data-disabled/checkbox:text-muted group-data-disabled/checkbox:group-data-selected/checkbox:border-border group-data-disabled/checkbox:group-data-selected/checkbox:bg-surface group-data-disabled/checkbox:group-data-selected/checkbox:text-muted group-data-focus-visible/checkbox:outline-2 group-data-focus-visible/checkbox:outline-offset-2 group-data-focus-visible/checkbox:outline-focus-ring';

const checkMarkClasses = 'hidden group-data-selected/checkbox:block';
const textClasses = `${labelClasses} pt-0.5 group-data-disabled/checkbox:text-muted`;
const metaIndentClasses = 'pl-9 empty:hidden';

// React Aria strips `data-*` from the hidden native input, so attach the test id via a stable ref callback.
function setCheckboxInputTestId(el: HTMLInputElement | null): void {
  el?.setAttribute('data-testid', 'checkbox-input');
}

/**
 * Boolean checkbox built on React Aria `CheckboxField` and `CheckboxButton`, for choices inside
 * forms saved on submit. For settings that apply immediately, use `Switch`.
 */
export function Checkbox({
  label,
  description,
  errorMessage,
  name,
  isRequired,
  validate,
  'data-testid': testId = 'checkbox',
  ...props
}: CheckboxProps) {
  const { t } = useTranslation();
  const serverValidationErrors = useContext(FormValidationContext);
  const hasCallerValidation =
    validate !== undefined || hasFormValidationError(serverValidationErrors, name);

  const resolveError = (validation: ValidationResult): string => {
    if (typeof errorMessage === 'function') return errorMessage(validation);
    if (errorMessage !== undefined) return errorMessage;
    if (validation.validationDetails.valueMissing) return t('field.error.requiredCheckbox');
    return fieldErrorMessage({ validation, t, hasCallerValidation });
  };

  return (
    <CheckboxField
      {...props}
      {...(name !== undefined ? { name } : {})}
      {...(isRequired !== undefined ? { isRequired } : {})}
      {...(validate !== undefined ? { validate } : {})}
      inputRef={setCheckboxInputTestId}
      data-testid={testId}
      className={fieldWrapperClasses}
    >
      <CheckboxButton data-testid="checkbox-control" className={controlClasses}>
        <span aria-hidden="true" className={boxClasses}>
          <span className={checkMarkClasses}>
            <Icon name="check" />
          </span>
        </span>
        <span className={textClasses}>
          {label}
          {isRequired && <RequiredMark />}
        </span>
      </CheckboxButton>
      {description !== undefined && (
        <div className={metaIndentClasses}>
          <FieldDescription description={description} />
        </div>
      )}
      <div className={metaIndentClasses}>
        <FieldErrorText resolveMessage={resolveError} />
      </div>
    </CheckboxField>
  );
}
