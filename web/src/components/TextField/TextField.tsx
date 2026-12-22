import { useContext } from 'react';
import {
  FormValidationContext,
  Input,
  TextField as AriaTextField,
  type TextFieldProps as AriaTextFieldProps,
  type ValidationResult,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { fieldErrorMessage, hasFormValidationError } from '../Field/fieldErrorMessage';
import {
  FieldDescription,
  FieldErrorText,
  FieldLabel,
  fieldWrapperClasses,
  inputSurfaceClasses,
} from '../Field/FieldParts';

export type TextFieldType = 'text' | 'email' | 'password' | 'url';

export type TextFieldProps = Omit<
  AriaTextFieldProps,
  'className' | 'style' | 'children' | 'type'
> & {
  label: string;
  description?: string;
  type?: TextFieldType;
  errorMessage?: string | ((validation: ValidationResult) => string);
  'data-testid'?: string;
};

/**
 * Text input field built on React Aria `TextField` with a visible label, optional description,
 * translated native validation messages, and theme-token styling.
 */
export function TextField({
  label,
  description,
  type = 'text',
  errorMessage,
  name,
  isRequired,
  minLength,
  maxLength,
  validate,
  'data-testid': testId = 'text-field',
  ...props
}: TextFieldProps) {
  const { t } = useTranslation();
  const serverValidationErrors = useContext(FormValidationContext);
  const hasCallerValidation =
    validate !== undefined || hasFormValidationError(serverValidationErrors, name);

  const resolveError = (validation: ValidationResult): string => {
    if (typeof errorMessage === 'function') return errorMessage(validation);
    if (errorMessage !== undefined) return errorMessage;
    return fieldErrorMessage({
      validation,
      t,
      hasCallerValidation,
      type,
      ...(minLength !== undefined ? { minLength } : {}),
      ...(maxLength !== undefined ? { maxLength } : {}),
    });
  };

  return (
    <AriaTextField
      {...props}
      {...(name !== undefined ? { name } : {})}
      type={type}
      {...(isRequired !== undefined ? { isRequired } : {})}
      {...(minLength !== undefined ? { minLength } : {})}
      {...(maxLength !== undefined ? { maxLength } : {})}
      {...(validate !== undefined ? { validate } : {})}
      data-testid={testId}
      className={fieldWrapperClasses}
    >
      <FieldLabel label={label} {...(isRequired !== undefined ? { isRequired } : {})} />
      <Input data-testid="text-field-input" className={inputSurfaceClasses} />
      {description !== undefined && <FieldDescription description={description} />}
      <FieldErrorText resolveMessage={resolveError} />
    </AriaTextField>
  );
}
