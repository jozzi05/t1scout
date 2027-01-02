import { useContext } from 'react';
import {
  Button,
  FormValidationContext,
  ListBox,
  ListBoxItem,
  Popover,
  Select as AriaSelect,
  SelectValue,
  type Key,
  type SelectProps as AriaSelectProps,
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
import { Icon } from '../Icon/Icon';

export interface SelectItem {
  /** Kebab-case identifier used for selection values and derived option test ids. */
  id: string;
  label: string;
  isDisabled?: boolean;
}

export type SelectProps = Omit<
  AriaSelectProps<SelectItem>,
  | 'className'
  | 'style'
  | 'children'
  | 'selectionMode'
  | 'selectedKey'
  | 'defaultSelectedKey'
  | 'onSelectionChange'
  | 'value'
  | 'defaultValue'
  | 'onChange'
> & {
  label: string;
  description?: string;
  items: ReadonlyArray<SelectItem>;
  value?: string | null;
  defaultValue?: string | null;
  onChange?: (id: string | null) => void;
  errorMessage?: string | ((validation: ValidationResult) => string);
  'data-testid'?: string;
};

const selectRootClasses = `group/select ${fieldWrapperClasses}`;
const triggerClasses = `${inputSurfaceClasses} flex items-start justify-between gap-2 py-2.5 text-left group-data-disabled/select:cursor-not-allowed group-data-disabled/select:bg-surface group-data-disabled/select:text-muted group-data-invalid/select:border-2 group-data-invalid/select:border-danger data-focus-visible:outline-2 data-focus-visible:outline-offset-2 data-focus-visible:outline-focus-ring`;
const valueClasses = 'min-w-0 flex-1 whitespace-normal break-words data-placeholder:text-muted';
const chevronClasses = 'mt-0.5 shrink-0 text-muted';
const popoverClasses =
  'min-w-trigger flex flex-col overflow-hidden rounded-popover border border-border bg-surface-raised shadow-popover';
const listBoxClasses = 'min-h-0 flex-1 overflow-y-auto p-1 outline-none';
const optionClasses =
  'group flex min-h-11 cursor-pointer items-center justify-between gap-2 rounded-sm px-3 py-2 text-base text-on-surface outline-none select-none data-focused:bg-surface data-focused:outline-2 data-focused:outline-solid data-focused:-outline-offset-2 data-focused:outline-focus-ring data-selected:font-medium data-disabled:cursor-not-allowed data-disabled:text-muted';
const optionLabelClasses = 'min-w-0 flex-1 whitespace-normal break-words';
const checkMarkClasses =
  'hidden shrink-0 text-primary group-data-selected:block group-data-disabled:text-muted';

function toStringId(key: Key | null): string | null {
  return typeof key === 'string' ? key : null;
}

/**
 * Single-selection dropdown built on React Aria `Select`, for lists of 5 or more options.
 * For 2–4 options that should stay visible at once, use `RadioGroup`.
 */
export function Select({
  label,
  description,
  items,
  value,
  defaultValue,
  onChange,
  placeholder,
  errorMessage,
  name,
  isRequired,
  validate,
  'data-testid': testId = 'select',
  ...props
}: SelectProps) {
  const { t } = useTranslation();
  const serverValidationErrors = useContext(FormValidationContext);
  const hasCallerValidation =
    validate !== undefined || hasFormValidationError(serverValidationErrors, name);

  const resolveError = (validation: ValidationResult): string => {
    if (typeof errorMessage === 'function') return errorMessage(validation);
    if (errorMessage !== undefined) return errorMessage;
    if (validation.validationDetails.valueMissing) return t('field.error.requiredSelect');
    return fieldErrorMessage({ validation, t, hasCallerValidation });
  };

  const handleChange = (key: Key | null): void => {
    onChange?.(toStringId(key));
  };

  return (
    <AriaSelect
      {...props}
      {...(name !== undefined ? { name } : {})}
      {...(value !== undefined ? { value } : {})}
      {...(defaultValue !== undefined ? { defaultValue } : {})}
      {...(onChange !== undefined ? { onChange: handleChange } : {})}
      {...(isRequired !== undefined ? { isRequired } : {})}
      {...(validate !== undefined ? { validate } : {})}
      placeholder={placeholder ?? t('select.placeholder')}
      data-testid={testId}
      className={selectRootClasses}
    >
      <FieldLabel
        label={label}
        {...(isRequired !== undefined ? { isRequired } : {})}
        announceRequired
      />
      <Button data-testid={`${testId}-trigger`} className={triggerClasses}>
        <SelectValue className={valueClasses} />
        <span aria-hidden="true" className={chevronClasses}>
          <Icon name="chevron-down" />
        </span>
      </Button>
      {description !== undefined && <FieldDescription description={description} />}
      <FieldErrorText resolveMessage={resolveError} />
      <Popover containerPadding={0} className={popoverClasses}>
        <ListBox data-testid={`${testId}-listbox`} items={items} className={listBoxClasses}>
          {(item) => (
            <ListBoxItem
              id={item.id}
              textValue={item.label}
              {...(item.isDisabled !== undefined ? { isDisabled: item.isDisabled } : {})}
              data-testid={`${testId}-option-${item.id}`}
              className={optionClasses}
            >
              <span className={optionLabelClasses}>{item.label}</span>
              <span aria-hidden="true" className={checkMarkClasses}>
                <Icon name="check" />
              </span>
            </ListBoxItem>
          )}
        </ListBox>
      </Popover>
    </AriaSelect>
  );
}
