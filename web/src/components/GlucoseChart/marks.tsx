export interface ChartMarkProps {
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

function svgProps({ className, x, y, width, height, 'data-testid': testId }: ChartMarkProps) {
  return {
    viewBox: '0 0 20 20',
    className: className ?? defaultClasses,
    'aria-hidden': true as const,
    focusable: 'false' as const,
    ...(x !== undefined ? { x } : {}),
    ...(y !== undefined ? { y } : {}),
    ...(width !== undefined ? { width } : {}),
    ...(height !== undefined ? { height } : {}),
    ...(testId !== undefined ? { 'data-testid': testId } : {}),
  };
}

/** Meter (MBG) reading marker: solid diamond. */
export function MeterMark(props: ChartMarkProps) {
  return (
    <svg {...svgProps(props)}>
      <polygon points="10,2 18,10 10,18 2,10" fill="currentColor" />
    </svg>
  );
}

/** Carbohydrates marker: solid square. */
export function CarbsMark(props: ChartMarkProps) {
  return (
    <svg {...svgProps(props)}>
      <rect x="3" y="3" width="14" height="14" fill="currentColor" />
    </svg>
  );
}

/** Insulin marker: solid vertical bar. */
export function InsulinMark(props: ChartMarkProps) {
  return (
    <svg {...svgProps(props)}>
      <rect x="7.5" y="2" width="5" height="16" rx="1" fill="currentColor" />
    </svg>
  );
}

/** Treatment note marker: hollow ring. */
export function NoteMark(props: ChartMarkProps) {
  return (
    <svg {...svgProps(props)}>
      <circle
        cx="10"
        cy="10"
        r="6.5"
        fill="none"
        stroke="currentColor"
        strokeWidth={2}
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  );
}

/**
 * Below-sensor-range marker on the bottom domain edge: open downward chevron, no fill and no bar,
 * distinct from the filled triangle-plus-bar `urgent-low` `RangeMark` and the outlined closed `low`
 * triangle.
 */
export function BelowRangeCaret(props: ChartMarkProps) {
  return (
    <svg {...svgProps(props)}>
      <path
        d="M2.5 5.5 L10 14.5 L17.5 5.5"
        fill="none"
        stroke="currentColor"
        strokeWidth={2}
        vectorEffect="non-scaling-stroke"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/**
 * Above-sensor-range marker on the top domain edge: open upward chevron, no fill and no bar,
 * distinct from the bar-plus-filled-triangle `urgent-high` `RangeMark` and the outlined closed
 * `high` triangle.
 */
export function AboveRangeCaret(props: ChartMarkProps) {
  return (
    <svg {...svgProps(props)}>
      <path
        d="M2.5 14.5 L10 5.5 L17.5 14.5"
        fill="none"
        stroke="currentColor"
        strokeWidth={2}
        vectorEffect="non-scaling-stroke"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
