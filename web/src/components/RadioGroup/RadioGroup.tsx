import { useCallback, useContext } from 'react';
import {
  FormValidationContext,
  RadioButton,
  RadioField,
  RadioGroup as AriaRadioGroup,
  type RadioGroupProps as AriaRadioGroupProps,
  type ValidationResult,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import { fieldErrorMessage, hasFormValidationError } from '../Field/fieldErrorMessage';
import {
  choiceIndicatorBaseClasses,
  choiceMetaIndentClasses,
  choiceRowBaseClasses,
  FieldDescription,
  FieldErrorText,
  FieldLabel,
  fieldWrapperClasses,
  labelClasses,
} from '../Field/FieldParts';
import { RadioMark } from '../Marks/RadioMark';

export interface RadioOption {
  /** Kebab-case identifier used for the radio value and derived option test ids. */
  id: string;
  label: string;
  description?: string;
  isDisabled?: boolean;
}

export type RadioGroupProps = Omit<AriaRadioGroupProps, 'className' | 'style' | 'children'> & {
  label: string;
  description?: string;
  items: ReadonlyArray<RadioOption>;
  errorMessage?: string | ((validation: ValidationResult) => string);
  'data-testid'?: string;
};

const verticalOptionsClasses = 'flex flex-col gap-1';
const verticalDescribedOptionsClasses = 'flex flex-col gap-3';
const horizontalOptionsClasses = 'flex flex-row flex-wrap gap-x-4 gap-y-1';
const horizontalDescribedOptionsClasses = 'flex flex-row flex-wrap gap-x-4 gap-y-3';
const verticalOptionFieldClasses = fieldWrapperClasses;
const verticalDescribedOptionFieldClasses = 'flex w-full flex-col gap-0';
const horizontalOptionFieldClasses = 'flex w-fit flex-col gap-1.5';
const horizontalDescribedOptionFieldClasses = 'flex w-fit flex-col gap-0';
const radioControlClasses = `group/radio ${choiceRowBaseClasses}`;
const radioCircleClasses = `${choiceIndicatorBaseClasses} rounded-full group-data-selected/radio:border-primary group-data-selected/radio:text-primary group-data-invalid/radio:border-2 group-data-invalid/radio:border-danger group-data-disabled/radio:border-border group-data-disabled/radio:bg-surface group-data-disabled/radio:text-muted group-data-focus-visible/radio:outline-2 group-data-focus-visible/radio:outline-offset-2 group-data-focus-visible/radio:outline-focus-ring`;
const radioMarkClasses = 'hidden size-2.5 group-data-selected/radio:block';
const optionTextClasses = `${labelClasses} pt-0.5 group-data-disabled/radio:text-muted`;

interface RadioOptionRowProps {
  groupTestId: string;
  option: RadioOption;
  isHorizontal: boolean;
  hasDescriptions: boolean;
}

function RadioOptionRow({
  groupTestId,
  option,
  isHorizontal,
  hasDescriptions,
}: RadioOptionRowProps) {
  const inputTestId = `${groupTestId}-option-${option.id}-input`;

  // React Aria strips `data-*` from the hidden native input, so attach the test id via a stable ref callback.
  const setInputTestId = useCallback(
    (el: HTMLInputElement | null): void => {
      el?.setAttribute('data-testid', inputTestId);
    },
    [inputTestId],
  );

  const optionFieldClasses = isHorizontal
    ? hasDescriptions
      ? horizontalDescribedOptionFieldClasses
      : horizontalOptionFieldClasses
    : hasDescriptions
      ? verticalDescribedOptionFieldClasses
      : verticalOptionFieldClasses;

  return (
    <RadioField
      value={option.id}
      {...(option.isDisabled !== undefined ? { isDisabled: option.isDisabled } : {})}
      inputRef={setInputTestId}
      data-testid={`${groupTestId}-option-${option.id}`}
      className={optionFieldClasses}
    >
      <RadioButton
        data-testid={`${groupTestId}-option-${option.id}-control`}
        className={radioControlClasses}
      >
        <span aria-hidden="true" className={radioCircleClasses}>
          <RadioMark className={radioMarkClasses} />
        </span>
        <span className={optionTextClasses}>{option.label}</span>
      </RadioButton>
      {option.description !== undefined && (
        <div className={choiceMetaIndentClasses}>
          <FieldDescription
            description={option.description}
            data-testid={`${groupTestId}-option-${option.id}-description`}
          />
        </div>
      )}
    </RadioField>
  );
}

/**
 * Single-choice radio group built on React Aria `RadioGroup`, `RadioField` and `RadioButton`,
 * for 2–4 mutually exclusive options that should stay visible at once. For 5 or more options,
 * use `Select`.
 */
export function RadioGroup({
  label,
  description,
  items,
  orientation = 'vertical',
  errorMessage,
  name,
  isRequired,
  validate,
  'data-testid': testId = 'radio-group',
  ...props
}: RadioGroupProps) {
  const { t } = useTranslation();
  const serverValidationErrors = useContext(FormValidationContext);
  const hasCallerValidation =
    validate !== undefined || hasFormValidationError(serverValidationErrors, name);

  const resolveError = (validation: ValidationResult): string => {
    if (typeof errorMessage === 'function') return errorMessage(validation);
    if (errorMessage !== undefined) return errorMessage;
    if (validation.validationDetails.valueMissing) return t('field.error.requiredRadio');
    return fieldErrorMessage({ validation, t, hasCallerValidation });
  };

  const hasDescriptions = items.some((item) => item.description !== undefined);
  const optionsClasses =
    orientation === 'horizontal'
      ? hasDescriptions
        ? horizontalDescribedOptionsClasses
        : horizontalOptionsClasses
      : hasDescriptions
        ? verticalDescribedOptionsClasses
        : verticalOptionsClasses;

  return (
    <AriaRadioGroup
      {...props}
      {...(name !== undefined ? { name } : {})}
      orientation={orientation}
      {...(isRequired !== undefined ? { isRequired } : {})}
      {...(validate !== undefined ? { validate } : {})}
      data-testid={testId}
      className={fieldWrapperClasses}
    >
      <FieldLabel label={label} {...(isRequired !== undefined ? { isRequired } : {})} />
      {description !== undefined && <FieldDescription description={description} />}
      <div className={optionsClasses}>
        {items.map((option) => (
          <RadioOptionRow
            key={option.id}
            groupTestId={testId}
            option={option}
            isHorizontal={orientation === 'horizontal'}
            hasDescriptions={hasDescriptions}
          />
        ))}
      </div>
      <FieldErrorText resolveMessage={resolveError} />
    </AriaRadioGroup>
  );
}
