import { useTranslation } from 'react-i18next';

import { useNow } from './useNow';

export interface TimeAgoProps {
  date: Date | number;
  now?: Date;
  'data-testid'?: string;
}

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

const rootClasses = 'text-sm text-muted';

function formatRelativeTime(diffMs: number, locale: string): string {
  const rtf = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' });
  if (diffMs < HOUR_MS) {
    return rtf.format(-Math.floor(diffMs / MINUTE_MS), 'minute');
  }
  if (diffMs < DAY_MS) {
    return rtf.format(-Math.floor(diffMs / HOUR_MS), 'hour');
  }
  return rtf.format(-Math.floor(diffMs / DAY_MS), 'day');
}

/**
 * Displays a locale-aware relative timestamp inside a semantic `<time dateTime="...">` element.
 * Updates every 60 seconds unless a fixed `now` prop is supplied. Invalid dates render the
 * "no reading" placeholder without throwing or emitting `dateTime="Invalid Date"`.
 */
export function TimeAgo({ date, now, 'data-testid': testId = 'time-ago' }: TimeAgoProps) {
  const { t, i18n } = useTranslation();
  const liveNow = useNow(MINUTE_MS, now === undefined);
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const rawTimestamp = date instanceof Date ? date.getTime() : date;
  const parsedDate = new Date(rawTimestamp);
  const timestamp = parsedDate.getTime();

  if (Number.isNaN(timestamp)) {
    return (
      <span
        role="img"
        aria-label={t('glucose.noReadingLabel')}
        data-testid={testId}
        className={rootClasses}
      >
        <span aria-hidden="true">{t('glucose.noReading')}</span>
      </span>
    );
  }

  const effectiveNow = now ?? liveNow;
  const diffMs = effectiveNow.getTime() - timestamp;
  const label = diffMs < MINUTE_MS ? t('glucose.justNow') : formatRelativeTime(diffMs, locale);

  return (
    <time dateTime={parsedDate.toISOString()} data-testid={testId} className={rootClasses}>
      {label}
    </time>
  );
}
