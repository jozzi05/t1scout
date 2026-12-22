import {
  Check,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  ChevronsUpDown,
  Circle,
  CircleAlert,
  Info,
  Menu,
  OctagonX,
  TriangleAlert,
  X,
  type LucideIcon,
} from 'lucide-react';

export type IconName =
  | 'check'
  | 'chevron-down'
  | 'chevron-right'
  | 'chevron-up'
  | 'chevrons-up-down'
  | 'circle'
  | 'circle-alert'
  | 'info'
  | 'menu'
  | 'octagon-x'
  | 'triangle-alert'
  | 'x';

export type IconSize = 'xs' | 'sm';

export interface IconProps {
  name: IconName;
  size?: IconSize;
  'data-testid'?: string;
}

const icons: Record<IconName, LucideIcon> = {
  check: Check,
  'chevron-down': ChevronDown,
  'chevron-right': ChevronRight,
  'chevron-up': ChevronUp,
  'chevrons-up-down': ChevronsUpDown,
  circle: Circle,
  'circle-alert': CircleAlert,
  info: Info,
  menu: Menu,
  'octagon-x': OctagonX,
  'triangle-alert': TriangleAlert,
  x: X,
};

// Keep CSS size and viewBox strokeWidth together so the drawn stroke stays 2 px at every size:
// Lucide uses a 24x24 viewBox, so `3 / 24 * 16 = 2 px` (sm) and `4 / 24 * 12 = 2 px` (xs).
const sizeClasses: Record<IconSize, { className: string; strokeWidth: number }> = {
  xs: { className: 'size-3 shrink-0', strokeWidth: 4 },
  sm: { className: 'size-4 shrink-0', strokeWidth: 3 },
};

/**
 * Decorative outline icon from Lucide, always `aria-hidden="true"` and drawn in `currentColor`.
 * Meaning must live on the parent element (label, tone word or `aria-label`).
 */
export function Icon({ name, size = 'sm', 'data-testid': testId }: IconProps) {
  const Glyph = icons[name];
  const { className, strokeWidth } = sizeClasses[size];

  return (
    <Glyph
      aria-hidden="true"
      className={className}
      strokeWidth={strokeWidth}
      data-testid={testId}
    />
  );
}
