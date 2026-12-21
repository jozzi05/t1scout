import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { normalizeDirection, type Direction } from '../../glucose/direction';

export interface TrendArrowProps {
  direction: string | null | undefined;
  'data-testid'?: string;
}

const rootClasses = 'inline-flex items-center justify-center text-on-surface';
const iconClasses = 'inline-block size-6 shrink-0';

function TrendSvg({ children }: { children: ReactNode }): ReactNode {
  return (
    <svg
      viewBox="0 0 24 24"
      className={iconClasses}
      aria-hidden="true"
      focusable="false"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.2"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {children}
    </svg>
  );
}

function DirectionGlyph({ direction }: { direction: Direction }): ReactNode {
  switch (direction) {
    case 'TripleUp':
      return (
        <TrendSvg>
          <path d="M12 20V5" />
          <path d="M6 10l6-6 6 6" />
          <path d="M7 14.5l5-5 5 5" />
          <path d="M8 19l4-4 4 4" />
        </TrendSvg>
      );
    case 'DoubleUp':
      return (
        <TrendSvg>
          <path d="M8 19V5" />
          <path d="M4 9l4-4 4 4" />
          <path d="M16 19V5" />
          <path d="M12 9l4-4 4 4" />
        </TrendSvg>
      );
    case 'SingleUp':
      return (
        <TrendSvg>
          <path d="M12 19V5" />
          <path d="M6 11l6-6 6 6" />
        </TrendSvg>
      );
    case 'FortyFiveUp':
      return (
        <TrendSvg>
          <path d="M6 18L18 6" />
          <path d="M9 6h9v9" />
        </TrendSvg>
      );
    case 'Flat':
      return (
        <TrendSvg>
          <path d="M5 12h14" />
          <path d="M13 6l6 6-6 6" />
        </TrendSvg>
      );
    case 'FortyFiveDown':
      return (
        <TrendSvg>
          <path d="M6 6l12 12" />
          <path d="M18 9v9H9" />
        </TrendSvg>
      );
    case 'SingleDown':
      return (
        <TrendSvg>
          <path d="M12 5v14" />
          <path d="M6 13l6 6 6-6" />
        </TrendSvg>
      );
    case 'DoubleDown':
      return (
        <TrendSvg>
          <path d="M8 5v14" />
          <path d="M4 15l4 4 4-4" />
          <path d="M16 5v14" />
          <path d="M12 15l4 4 4-4" />
        </TrendSvg>
      );
    case 'TripleDown':
      return (
        <TrendSvg>
          <path d="M12 4v15" />
          <path d="M6 14l6 6 6-6" />
          <path d="M7 9.5l5 5 5-5" />
          <path d="M8 5l4 4 4-4" />
        </TrendSvg>
      );
    case 'NOT COMPUTABLE':
      return (
        <TrendSvg>
          <path d="M6 12h12" />
        </TrendSvg>
      );
    case 'RATE OUT OF RANGE':
      return (
        <TrendSvg>
          <path d="M12 4v16" />
          <path d="M8 8l4-4 4 4" />
          <path d="M8 16l4 4 4-4" />
        </TrendSvg>
      );
    case 'NONE':
      return (
        <TrendSvg>
          <path d="M4 12h16" />
          <path d="M8 8l-4 4 4 4" />
          <path d="M16 8l4 4-4 4" />
          <path d="M12 6v12" />
        </TrendSvg>
      );
  }
}

/**
 * Displays a Nightscout glucose trend arrow with an accessible name.
 * Normalises direction aliases and maps unknown values to `NONE` ("No trend").
 */
export function TrendArrow({ direction, 'data-testid': testId = 'trend-arrow' }: TrendArrowProps) {
  const { t } = useTranslation();
  const normalized = normalizeDirection(direction);

  const label = (): string => {
    switch (normalized) {
      case 'TripleUp':
        return t('glucose.direction.TripleUp');
      case 'DoubleUp':
        return t('glucose.direction.DoubleUp');
      case 'SingleUp':
        return t('glucose.direction.SingleUp');
      case 'FortyFiveUp':
        return t('glucose.direction.FortyFiveUp');
      case 'Flat':
        return t('glucose.direction.Flat');
      case 'FortyFiveDown':
        return t('glucose.direction.FortyFiveDown');
      case 'SingleDown':
        return t('glucose.direction.SingleDown');
      case 'DoubleDown':
        return t('glucose.direction.DoubleDown');
      case 'TripleDown':
        return t('glucose.direction.TripleDown');
      case 'NOT COMPUTABLE':
        return t('glucose.direction.NOT COMPUTABLE');
      case 'RATE OUT OF RANGE':
        return t('glucose.direction.RATE OUT OF RANGE');
      case 'NONE':
        return t('glucose.direction.NONE');
    }
  };

  return (
    <span role="img" aria-label={label()} data-testid={testId} className={rootClasses}>
      <DirectionGlyph direction={normalized} />
    </span>
  );
}
