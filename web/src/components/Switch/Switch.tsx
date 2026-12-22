import {
  SwitchButton,
  SwitchField,
  type SwitchFieldProps as AriaSwitchFieldProps,
} from 'react-aria-components';

import { FieldDescription, fieldWrapperClasses, labelClasses } from '../Field/FieldParts';
import { Icon } from '../Icon/Icon';

export type SwitchProps = Omit<
  AriaSwitchFieldProps,
  | 'className'
  | 'style'
  | 'children'
  | 'name'
  | 'value'
  | 'form'
  | 'isRequired'
  | 'isInvalid'
  | 'validate'
  | 'validationBehavior'
  | 'isReadOnly'
  | 'inputRef'
> & {
  label: string;
  description?: string;
  'data-testid'?: string;
};

const controlClasses =
  'group/switch inline-flex min-h-11 w-fit cursor-pointer items-start gap-3 py-2.5 select-none data-disabled:cursor-not-allowed';

const trackClasses =
  'inline-flex h-6 w-11 shrink-0 items-center rounded-full border border-border bg-surface-raised p-0.5 transition-colors group-data-selected/switch:border-primary group-data-selected/switch:bg-primary group-data-disabled/switch:border-border group-data-disabled/switch:bg-surface group-data-disabled/switch:group-data-selected/switch:border-border group-data-disabled/switch:group-data-selected/switch:bg-surface group-data-focus-visible/switch:outline-2 group-data-focus-visible/switch:outline-offset-2 group-data-focus-visible/switch:outline-focus-ring';

const thumbClasses =
  'flex size-5 items-center justify-center rounded-full border border-border bg-surface-raised text-on-surface transition-transform group-data-selected/switch:translate-x-4.5 group-data-selected/switch:border-transparent group-data-selected/switch:text-primary group-data-disabled/switch:border-border group-data-disabled/switch:bg-surface group-data-disabled/switch:text-muted group-data-disabled/switch:group-data-selected/switch:border-border group-data-disabled/switch:group-data-selected/switch:bg-surface group-data-disabled/switch:group-data-selected/switch:text-muted';

const checkMarkClasses = 'hidden group-data-selected/switch:block';
const textClasses = `${labelClasses} pt-0.5 group-data-disabled/switch:text-muted`;
const metaIndentClasses = 'pl-14';

// React Aria strips `data-*` from the hidden native input, so attach the test id via a stable ref callback.
function setSwitchInputTestId(el: HTMLInputElement | null): void {
  el?.setAttribute('data-testid', 'switch-input');
}

/**
 * Boolean switch built on React Aria `SwitchField` and `SwitchButton`, for settings that apply
 * immediately. Control it from server state; on a failed save keep the old value and show an
 * `Alert` or `Toast`. Never disable while saving (a disabled input drops keyboard focus). For
 * choices inside forms saved on submit, use `Checkbox`.
 */
export function Switch({
  label,
  description,
  'data-testid': testId = 'switch',
  ...props
}: SwitchProps) {
  return (
    <SwitchField
      {...props}
      inputRef={setSwitchInputTestId}
      data-testid={testId}
      className={fieldWrapperClasses}
    >
      <SwitchButton data-testid="switch-control" className={controlClasses}>
        <span aria-hidden="true" className={trackClasses}>
          <span className={thumbClasses}>
            <span className={checkMarkClasses}>
              <Icon name="check" size="xs" />
            </span>
          </span>
        </span>
        <span className={textClasses}>{label}</span>
      </SwitchButton>
      {description !== undefined && (
        <div className={metaIndentClasses}>
          <FieldDescription description={description} />
        </div>
      )}
    </SwitchField>
  );
}
