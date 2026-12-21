import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import {
  classifyGlucose,
  DEFAULT_THRESHOLDS,
  readGlucose,
  type GlucoseRange,
  type GlucoseUnit,
  type Thresholds,
} from '../../glucose/format';

export type GlucoseValueSize = 'md' | 'lg';

export interface GlucoseValueProps {
  mgdl: number | null;
  unit: GlucoseUnit;
  thresholds?: Thresholds;
  isStale?: boolean;
  size?: GlucoseValueSize;
  'data-testid'?: string;
}

const rootClasses = 'inline-flex flex-wrap items-baseline gap-x-2 gap-y-0.5 font-semibold';

const sizeClasses: Record<GlucoseValueSize, string> = {
  md: 'text-xl',
  lg: 'text-3xl',
};

const rangeClasses: Record<GlucoseRange, string> = {
  'urgent-low': 'text-glucose-urgent-low',
  low: 'text-glucose-low',
  'in-range': 'text-glucose-in-range',
  high: 'text-glucose-high',
  'urgent-high': 'text-glucose-urgent-high',
};

const unitClasses = 'text-sm font-normal';
const metaClasses = 'inline-flex items-baseline gap-1 text-sm font-medium';
const glyphClasses = 'inline-block size-4 shrink-0 self-center';

function RangeGlyph({ range }: { range: GlucoseRange }): ReactNode {
  switch (range) {
    case 'urgent-low':
      return (
        <svg viewBox="0 0 20 20" className={glyphClasses} aria-hidden="true" focusable="false">
          <polygon points="10,13 3,3 17,3" fill="currentColor" />
          <rect x="3" y="15" width="14" height="2.5" rx="1" fill="currentColor" />
        </svg>
      );
    case 'low':
      return (
        <svg viewBox="0 0 20 20" className={glyphClasses} aria-hidden="true" focusable="false">
          <polygon
            points="10,15 3,5 17,5"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinejoin="round"
          />
        </svg>
      );
    case 'in-range':
      return (
        <svg viewBox="0 0 20 20" className={glyphClasses} aria-hidden="true" focusable="false">
          <circle cx="10" cy="10" r="5" fill="currentColor" />
        </svg>
      );
    case 'high':
      return (
        <svg viewBox="0 0 20 20" className={glyphClasses} aria-hidden="true" focusable="false">
          <polygon
            points="10,5 3,15 17,15"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinejoin="round"
          />
        </svg>
      );
    case 'urgent-high':
      return (
        <svg viewBox="0 0 20 20" className={glyphClasses} aria-hidden="true" focusable="false">
          <rect x="3" y="2.5" width="14" height="2.5" rx="1" fill="currentColor" />
          <polygon points="10,7 3,17 17,17" fill="currentColor" />
        </svg>
      );
  }
}

/**
 * Displays a glucose reading with unit, distinct range shape and range word so status is
 * never communicated by colour alone. Colour comes from semantic theme tokens; `isStale`
 * swaps only the colour to `stale` and adds a visible "stale" word while keeping the range word.
 */
export function GlucoseValue({
  mgdl,
  unit,
  thresholds = DEFAULT_THRESHOLDS,
  isStale = false,
  size = 'md',
  'data-testid': testId = 'glucose-value',
}: GlucoseValueProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const reading = readGlucose(mgdl, unit, locale);
  const unitText = unit === 'mmol/L' ? t('glucose.unit.mmol') : t('glucose.unit.mgdl');

  const rangeText = (range: GlucoseRange): string => {
    switch (range) {
      case 'urgent-low':
        return t('glucose.range.urgentLow');
      case 'low':
        return t('glucose.range.low');
      case 'in-range':
        return t('glucose.range.inRange');
      case 'high':
        return t('glucose.range.high');
      case 'urgent-high':
        return t('glucose.range.urgentHigh');
    }
  };

  // Other codes intentionally use the generic label to match Nightscout's pinned mapping
  // (lib/plugins/errorcodes.js:13-22).
  const sensorErrorText = (code: number): string => {
    switch (code) {
      case 1:
        return t('glucose.sensorErrorCode.1');
      case 3:
        return t('glucose.sensorErrorCode.3');
      case 5:
        return t('glucose.sensorErrorCode.5');
      case 10:
        return t('glucose.sensorErrorCode.10');
      case 12:
        return t('glucose.sensorErrorCode.12');
      default:
        return t('glucose.sensorError');
    }
  };

  let label: string;
  let primaryText: string;
  let range: GlucoseRange | null = null;
  let showUnit = false;
  let colorClass = 'text-muted';
  let stale = isStale;

  switch (reading.kind) {
    case 'none':
      label = t('glucose.noReadingLabel');
      primaryText = t('glucose.noReading');
      stale = false;
      break;
    case 'sensor-error': {
      const errorWord = sensorErrorText(reading.code);
      label = isStale ? t('glucose.sensorErrorLabelStale', { error: errorWord }) : errorWord;
      primaryText = errorWord;
      colorClass = isStale ? 'text-stale' : 'text-muted';
      break;
    }
    case 'below-range':
      range = 'urgent-low';
      label = isStale ? t('glucose.belowRangeLabelStale') : t('glucose.belowRangeLabel');
      primaryText = t('glucose.belowRange');
      colorClass = isStale ? 'text-stale' : rangeClasses[range];
      break;
    case 'above-range':
      range = 'urgent-high';
      label = isStale ? t('glucose.aboveRangeLabelStale') : t('glucose.aboveRangeLabel');
      primaryText = t('glucose.aboveRange');
      colorClass = isStale ? 'text-stale' : rangeClasses[range];
      break;
    case 'value': {
      range = classifyGlucose(reading.mgdl, unit, thresholds);
      const word = rangeText(range);
      label = isStale
        ? t('glucose.valueLabelStale', { value: reading.text, unit: unitText, range: word })
        : t('glucose.valueLabel', { value: reading.text, unit: unitText, range: word });
      primaryText = reading.text;
      showUnit = true;
      colorClass = isStale ? 'text-stale' : rangeClasses[range];
      break;
    }
  }

  return (
    <span
      role="img"
      aria-label={label}
      data-testid={testId}
      className={`${rootClasses} ${sizeClasses[size]} ${colorClass}`}
    >
      <span aria-hidden="true">{primaryText}</span>
      {showUnit && (
        <span aria-hidden="true" className={unitClasses}>
          {unitText}
        </span>
      )}
      {range !== null && (
        <span aria-hidden="true" className={metaClasses}>
          <RangeGlyph range={range} />
          <span>{rangeText(range)}</span>
        </span>
      )}
      {stale && (
        <span aria-hidden="true" className={metaClasses}>
          {t('glucose.stale')}
        </span>
      )}
    </span>
  );
}
