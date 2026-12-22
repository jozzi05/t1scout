import type { ReactNode } from 'react';

export type TextVariant = 'body' | 'muted' | 'small';
export type TextElement = 'p' | 'span';

export interface TextProps {
  /** Visual variant. `body` inherits colour; `muted` and `small` are for `surface`/`surface-raised`. */
  variant?: TextVariant;
  /** Semantic element. Defaults to `p`. Use `span` inside an existing paragraph. */
  as?: TextElement;
  id?: string;
  'data-testid'?: string;
  children: ReactNode;
}

const variantClasses: Record<TextVariant, string> = {
  body: 'text-base',
  muted: 'text-base text-muted',
  small: 'text-sm text-muted',
};

/** Body, muted or small text using theme type-scale tokens. */
export function Text({
  variant = 'body',
  as = 'p',
  id,
  'data-testid': testId = 'text',
  children,
}: TextProps) {
  const Tag = as;
  return (
    <Tag id={id} data-testid={testId} className={variantClasses[variant]}>
      {children}
    </Tag>
  );
}
