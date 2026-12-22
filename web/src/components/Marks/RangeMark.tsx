import type { ReactNode } from 'react';

import type { GlucoseRange } from '../../glucose/format';

export interface RangeMarkProps {
  range: GlucoseRange;
  /** Optional class override. Defaults to `inline-block size-4 shrink-0 self-center`. */
  className?: string;
  x?: number;
  y?: number;
  /** Explicit SVG width in user units (required for nested plot `<svg>` marks). */
  width?: number;
  /** Explicit SVG height in user units (required for nested plot `<svg>` marks). */
  height?: number;
  'data-testid'?: string;
}

const defaultClasses = 'inline-block size-4 shrink-0 self-center';

function rangePaths(range: GlucoseRange): ReactNode {
  switch (range) {
    case 'urgent-low':
      return (
        <>
          <polygon points="10,13.5 2,1.5 18,1.5" fill="currentColor" />
          <rect x="2" y="15.5" width="16" height="3" rx="1" fill="currentColor" />
        </>
      );
    case 'low':
      return (
        <polygon
          points="10,17 2,3 18,3"
          fill="none"
          stroke="currentColor"
          strokeWidth={1.5}
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
        />
      );
    case 'in-range':
      return <circle cx="10" cy="10" r="7" fill="currentColor" />;
    case 'high':
      return (
        <polygon
          points="10,3 2,17 18,17"
          fill="none"
          stroke="currentColor"
          strokeWidth={1.5}
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
        />
      );
    case 'urgent-high':
      return (
        <>
          <rect x="2" y="1.5" width="16" height="3" rx="1" fill="currentColor" />
          <polygon points="10,6.5 2,18.5 18,18.5" fill="currentColor" />
        </>
      );
  }
}

/**
 * Decorative glucose range shape (`aria-hidden`) shared by `GlucoseValue`, the glucose chart
 * plot and its legend. Always pair with a translated range word so range is never conveyed by
 * colour alone.
 */
export function RangeMark({
  range,
  className,
  x,
  y,
  width,
  height,
  'data-testid': testId,
}: RangeMarkProps) {
  return (
    <svg
      viewBox="0 0 20 20"
      className={className ?? defaultClasses}
      aria-hidden="true"
      focusable="false"
      {...(x !== undefined ? { x } : {})}
      {...(y !== undefined ? { y } : {})}
      {...(width !== undefined ? { width } : {})}
      {...(height !== undefined ? { height } : {})}
      {...(testId !== undefined ? { 'data-testid': testId } : {})}
    >
      {rangePaths(range)}
    </svg>
  );
}
