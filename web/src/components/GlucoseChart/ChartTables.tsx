import { memo, useMemo } from 'react';
import { useTranslation } from 'react-i18next';

import type { GlucoseUnit, Thresholds } from '../../glucose/format';
import { Disclosure, type DisclosureHeadingLevel } from '../Disclosure/Disclosure';
import { EmptyState } from '../EmptyState/EmptyState';
import { GlucoseValue } from '../GlucoseValue/GlucoseValue';
import { Table, type TableColumn } from '../Table/Table';
import { TrendArrow } from '../TrendArrow/TrendArrow';
import type { ChartReading, ChartTreatment } from './model';
import type { ChartText } from './plotOptions';

const noteCellClasses = 'max-w-prose break-words';
/**
 * Layout containment: an open table (hundreds of rows) is not laid out again when the chart above it changes
 * on every frame of a drag. No paint containment, so focus rings are never clipped.
 */
const tablesClasses = 'flex flex-col gap-4 contain-layout';

export interface ChartTablesProps {
  /** Readings in the (deferred) visible window, oldest first. */
  readings: readonly ChartReading[];
  /** Treatments in the (deferred) visible window, oldest first. */
  treatments: readonly ChartTreatment[];
  /** Whether the loaded range has treatments: the treatments table is offered only then. */
  hasTreatments: boolean;
  unit: GlucoseUnit;
  thresholds: Thresholds;
  /** Time of the newest reading when the caller marks it stale. */
  staleAt: number | undefined;
  timeFormat: Intl.DateTimeFormat;
  text: ChartText;
  headingLevel: DisclosureHeadingLevel;
  readingsOpen: boolean;
  onReadingsOpenChange: (open: boolean) => void;
  treatmentsOpen: boolean;
  onTreatmentsOpenChange: (open: boolean) => void;
}

/**
 * The readings and treatments in the visible window, newest first; each table mounts only when expanded.
 * Memoized so it renders only when its (deferred) window changes, not on every frame of a drag.
 */
export const ChartTables = memo(function ChartTables({
  readings,
  treatments,
  hasTreatments,
  unit,
  thresholds,
  staleAt,
  timeFormat,
  text,
  headingLevel,
  readingsOpen,
  onReadingsOpenChange,
  treatmentsOpen,
  onTreatmentsOpenChange,
}: ChartTablesProps) {
  const { t } = useTranslation();

  const readingColumns = useMemo<TableColumn<ChartReading>[]>(
    () => [
      {
        id: 'time',
        label: t('glucoseChart.column.time'),
        cell: (item) => timeFormat.format(item.at),
      },
      {
        id: 'glucose',
        label: t('glucoseChart.column.glucose'),
        cell: (item) => (
          <GlucoseValue
            mgdl={item.mgdl}
            unit={unit}
            thresholds={thresholds}
            isStale={item.at === staleAt}
            data-testid={`glucose-chart-reading-${item.id}`}
          />
        ),
      },
      {
        id: 'trend',
        label: t('glucoseChart.column.trend'),
        cell: (item) => <TrendArrow direction={item.direction} />,
      },
    ],
    [t, timeFormat, unit, thresholds, staleAt],
  );
  const treatmentColumns = useMemo<TableColumn<ChartTreatment>[]>(
    () => [
      {
        id: 'time',
        label: t('glucoseChart.column.time'),
        cell: (item) => timeFormat.format(item.at),
      },
      {
        id: 'amount',
        label: t('glucoseChart.column.amount'),
        cell: (item) =>
          [
            item.carbs !== undefined ? text.carbs(item.carbs) : null,
            item.insulin !== undefined ? text.insulin(item.insulin) : null,
          ]
            .filter((part) => part !== null)
            .join(', '),
      },
      {
        id: 'notes',
        label: t('glucoseChart.column.notes'),
        cell: (item) => <span className={noteCellClasses}>{item.notes ?? ''}</span>,
      },
    ],
    [t, timeFormat, text],
  );
  const newestReadings = useMemo(() => readings.toReversed(), [readings]);
  const newestTreatments = useMemo(() => treatments.toReversed(), [treatments]);

  return (
    <div className={tablesClasses}>
      <Disclosure
        title={t('glucoseChart.readingsTitle')}
        headingLevel={headingLevel}
        isExpanded={readingsOpen}
        onExpandedChange={onReadingsOpenChange}
        data-testid="glucose-chart-readings"
      >
        {readingsOpen && (
          <Table
            aria-label={t('glucoseChart.readingsTitle')}
            columns={readingColumns}
            items={newestReadings}
            emptyState={<EmptyState title={t('glucoseChart.noReadingsInWindow')} />}
            data-testid="glucose-chart-readings-table"
          />
        )}
      </Disclosure>
      {hasTreatments && (
        <Disclosure
          title={t('glucoseChart.treatmentsTitle')}
          headingLevel={headingLevel}
          isExpanded={treatmentsOpen}
          onExpandedChange={onTreatmentsOpenChange}
          data-testid="glucose-chart-treatments"
        >
          {treatmentsOpen && (
            <Table
              aria-label={t('glucoseChart.treatmentsTitle')}
              columns={treatmentColumns}
              items={newestTreatments}
              emptyState={<EmptyState title={t('glucoseChart.noTreatmentsInWindow')} />}
              data-testid="glucose-chart-treatments-table"
            />
          )}
        </Disclosure>
      )}
    </div>
  );
});
