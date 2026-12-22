import type { GlucoseRange } from '../../glucose/format';
import { RangeMark } from '../Marks/RangeMark';
import type { PlottedSgv } from './layout';
import { AboveRangeCaret, BelowRangeCaret } from './marks';

export interface TraceProps {
  points: readonly PlottedSgv[];
  isStale: boolean;
  rootFontSize: number;
}

const rangeClasses: Record<GlucoseRange, string> = {
  'urgent-low': 'text-glucose-urgent-low',
  low: 'text-glucose-low',
  'in-range': 'text-glucose-in-range',
  high: 'text-glucose-high',
  'urgent-high': 'text-glucose-urgent-high',
};

const staleClasses = 'text-stale';

/**
 * Renders the SGV trace as range-coloured `RangeMark` dots (and open outward carets on the
 * domain edges for below/above-sensor-range readings). The last SGV is slightly larger and
 * uses `stale` colour while keeping its range shape when `isStale` is true.
 *
 * Switching to a connecting line later touches only this file and `layout.ts`.
 */
export function Trace({ points, isStale, rootFontSize }: TraceProps) {
  const dotPx = rootFontSize;
  const lastDotPx = 1.25 * rootFontSize;
  const caretPx = rootFontSize;
  const lastCaretPx = 1.25 * rootFontSize;

  return (
    <g>
      {points.map((point) => {
        const useStale = point.isLast && isStale;
        const colourClass = useStale ? staleClasses : rangeClasses[point.range];

        if (point.edge === 'below') {
          const sizePx = point.isLast ? lastCaretPx : caretPx;
          return (
            <BelowRangeCaret
              key={point.id}
              x={point.x - sizePx / 2}
              y={point.y - sizePx / 2}
              width={sizePx}
              height={sizePx}
              className={colourClass}
            />
          );
        }

        if (point.edge === 'above') {
          const sizePx = point.isLast ? lastCaretPx : caretPx;
          return (
            <AboveRangeCaret
              key={point.id}
              x={point.x - sizePx / 2}
              y={point.y - sizePx / 2}
              width={sizePx}
              height={sizePx}
              className={colourClass}
            />
          );
        }

        const sizePx = point.isLast ? lastDotPx : dotPx;
        return (
          <RangeMark
            key={point.id}
            range={point.range}
            x={point.x - sizePx / 2}
            y={point.y - sizePx / 2}
            width={sizePx}
            height={sizePx}
            className={colourClass}
          />
        );
      })}
    </g>
  );
}
