import type { ReactNode, Ref } from 'react';
import {
  Button as AriaButton,
  ProgressBar,
  type ButtonProps as AriaButtonProps,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';

export type ButtonVariant = 'primary' | 'secondary' | 'quiet' | 'quiet-on-tone' | 'danger';

export type ButtonProps = Omit<AriaButtonProps, 'className' | 'style' | 'children'> & {
  variant?: ButtonVariant;
  children: ReactNode;
  ref?: Ref<HTMLButtonElement>;
  'data-testid'?: string;
};

const baseClasses =
  'inline-flex min-h-button min-w-button cursor-pointer items-center justify-center gap-2 rounded-button border px-button text-base font-medium data-disabled:cursor-not-allowed data-disabled:border-border data-disabled:bg-surface data-disabled:text-muted data-disabled:shadow-none';

const variantClasses: Record<ButtonVariant, string> = {
  primary:
    'border-transparent bg-primary text-on-primary shadow-button data-hovered:shadow-button-hover data-pressed:shadow-none data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-on-primary',
  secondary:
    'border-transparent bg-secondary text-on-secondary shadow-button data-hovered:shadow-button-hover data-pressed:shadow-none data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-on-secondary',
  quiet: 'border-transparent bg-transparent text-primary data-hovered:border-border',
  'quiet-on-tone':
    'border-transparent bg-surface-raised text-primary data-hovered:border-border data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-focus-ring',
  danger:
    'border-transparent bg-danger text-on-danger shadow-button data-hovered:shadow-button-hover data-pressed:shadow-none data-focus-visible:outline-2 data-focus-visible:-outline-offset-4 data-focus-visible:outline-on-danger',
};

const spinnerClasses =
  'block size-4 animate-spin rounded-full border-2 border-current border-t-transparent';

/**
 * Interactive action button built on React Aria `Button` and themed with semantic tokens only.
 * Pending state uses React Aria's `isPending` behaviour and an indeterminate `ProgressBar`.
 * `isPending` does not block form submission: wrap the form in `Form` to drop submits while saving
 * (a single-field form still submits on Enter).
 * Use `quiet-on-tone` only for icon-only buttons on `warning`, `critical` or `success` fills
 * (requires `aria-label`); use `quiet` everywhere else.
 */
export function Button({
  variant = 'primary',
  isPending,
  children,
  'data-testid': testId = 'button',
  ...props
}: ButtonProps) {
  const { t } = useTranslation();

  return (
    <AriaButton
      {...props}
      {...(isPending !== undefined ? { isPending } : {})}
      data-testid={testId}
      className={`${baseClasses} ${variantClasses[variant]}`}
    >
      {isPending && (
        <ProgressBar isIndeterminate aria-label={t('button.pending')} data-testid="button-spinner">
          <span aria-hidden="true" className={spinnerClasses} />
        </ProgressBar>
      )}
      {children}
    </AriaButton>
  );
}
