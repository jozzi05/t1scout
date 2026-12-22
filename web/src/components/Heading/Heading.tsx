import type { ReactNode } from 'react';

import { headingSizeClasses, type HeadingLevel, type HeadingSize } from './headingStyles';

export type { HeadingLevel, HeadingSize };

export interface HeadingProps {
  /** Outline heading level (1–6). Only one level-1 heading per page. */
  level: HeadingLevel;
  /** Visual size from the text scale, independent of `level`. Defaults from `level`. */
  size?: HeadingSize;
  id?: string;
  'data-testid'?: string;
  children: ReactNode;
}

const defaultSizeByLevel: Record<HeadingLevel, HeadingSize> = {
  1: 'page',
  2: 'section',
  3: 'subsection',
  4: 'label',
  5: 'label',
  6: 'label',
};

const headingTags = {
  1: 'h1',
  2: 'h2',
  3: 'h3',
  4: 'h4',
  5: 'h5',
  6: 'h6',
} as const satisfies Record<HeadingLevel, `h${HeadingLevel}`>;

/**
 * Semantic heading (`h1`–`h6`) with visual size decoupled from outline level.
 * Colour inherits from the surrounding surface.
 */
export function Heading({
  level,
  size,
  id,
  'data-testid': testId = 'heading',
  children,
}: HeadingProps) {
  const HeadingTag = headingTags[level];
  const resolvedSize = size ?? defaultSizeByLevel[level];

  return (
    <HeadingTag id={id} data-testid={testId} className={headingSizeClasses[resolvedSize]}>
      {children}
    </HeadingTag>
  );
}
