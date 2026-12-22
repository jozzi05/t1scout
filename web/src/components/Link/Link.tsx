import type { ReactNode, Ref } from 'react';
import { Link as AriaLink, type LinkProps as AriaLinkProps } from 'react-aria-components';

export type LinkVariant = 'inline' | 'nav';

type Common = Omit<
  AriaLinkProps,
  'className' | 'style' | 'children' | 'target' | 'rel' | 'isDisabled' | 'aria-current'
> & {
  children: ReactNode;
  ref?: Ref<HTMLAnchorElement>;
  'data-testid'?: string;
  'aria-current'?: never;
};

export type LinkProps =
  | (Common & { variant?: 'inline'; isCurrent?: never })
  | (Common & { variant: 'nav'; isCurrent?: boolean });

const baseClasses = 'rounded-sm';

const variantClasses: Record<LinkVariant, string> = {
  inline: 'text-primary underline underline-offset-2 data-hovered:decoration-2',
  nav: 'flex min-h-11 items-center px-4 py-2 text-base text-on-surface data-hovered:bg-surface-raised data-pressed:bg-surface-raised data-pressed:underline data-current:border-s-4 data-current:border-primary data-current:ps-3 data-current:font-semibold',
};

/**
 * Navigation and inline link built on React Aria `Link` and themed with semantic tokens only.
 * The `nav` variant is designed to sit on `surface`.
 */
export function Link({
  variant = 'inline',
  isCurrent = false,
  children,
  'data-testid': testId = 'link',
  ...rest
}: LinkProps) {
  const currentProps: Pick<AriaLinkProps, 'aria-current'> =
    variant === 'nav' && isCurrent ? { 'aria-current': 'page' } : {};

  return (
    <AriaLink
      {...rest}
      {...currentProps}
      data-testid={testId}
      className={`${baseClasses} ${variantClasses[variant]}`}
    >
      {children}
    </AriaLink>
  );
}
