import { useTranslation } from 'react-i18next';

import { Card } from '../../../components/Card/Card';
import { EmptyState } from '../../../components/EmptyState/EmptyState';
import { GlucoseChart } from '../../../components/GlucoseChart/GlucoseChart';
import { GlucoseValue } from '../../../components/GlucoseValue/GlucoseValue';
import { Select } from '../../../components/Select/Select';
import { Table, type TableColumn } from '../../../components/Table/Table';
import { Text } from '../../../components/Text/Text';
import { readGlucose, type GlucoseRange, type GlucoseUnit } from '../../../glucose/format';
import {
  CONSENSUS_TARGETS,
  CONSENSUS_THRESHOLDS,
  glucoseStatistics,
  rangeShares,
  REPORT_DAYS,
  REPORT_END,
  REPORT_READINGS,
  REPORT_SPAN,
  REPORT_START,
  type ReportDay,
} from '../data';
import { PrototypeShell } from '../PrototypeShell';

export interface ReportScreenProps {
  unit?: GlucoseUnit;
}

interface RangeRow {
  id: GlucoseRange;
  name: string;
  limits: string;
  share: string;
  target: string;
}

const DEFAULT_PERIOD = '14-days';

const RANGE_ORDER: readonly GlucoseRange[] = [
  'urgent-high',
  'high',
  'in-range',
  'low',
  'urgent-low',
];

/**
 * Design prototype of a report: 14 days summarised the way the AGP report orders it (time in ranges,
 * statistics, the readings, then each day). The ranges are the consensus ranges, so the shares can stand next
 * to the consensus targets; the table and the chart's own summary count the same readings.
 */
export function ReportScreen({ unit = 'mmol/L' }: ReportScreenProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const unitText = unit === 'mmol/L' ? t('common.unit.mmol') : t('common.unit.mgdl');
  const percent = new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 });
  const percentOneDecimal = new Intl.NumberFormat(locale, {
    style: 'percent',
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  });
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  const day = new Intl.DateTimeFormat(locale, {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    timeZone: 'UTC',
  });
  const limit = (mgdl: number): string => {
    const reading = readGlucose(mgdl, unit, locale);
    return reading.kind === 'value' ? reading.text : t('glucose.noReading');
  };
  const { bgLow, bgTargetBottom, bgTargetTop, bgHigh } = CONSENSUS_THRESHOLDS;
  const limits: Record<GlucoseRange, string> = {
    'urgent-high': t('catalog.prototype.report.above', { value: limit(bgHigh), unit: unitText }),
    high: t('catalog.prototype.report.aboveUpTo', {
      from: limit(bgTargetTop),
      to: limit(bgHigh),
      unit: unitText,
    }),
    'in-range': t('catalog.prototype.report.fromTo', {
      from: limit(bgTargetBottom),
      to: limit(bgTargetTop),
      unit: unitText,
    }),
    low: t('catalog.prototype.report.fromToBelow', {
      from: limit(bgLow),
      to: limit(bgTargetBottom),
      unit: unitText,
    }),
    'urgent-low': t('catalog.prototype.report.below', { value: limit(bgLow), unit: unitText }),
  };
  const names: Record<GlucoseRange, string> = {
    'urgent-high': t('glucose.range.urgentHigh'),
    high: t('glucose.range.high'),
    'in-range': t('glucose.range.inRange'),
    low: t('glucose.range.low'),
    'urgent-low': t('glucose.range.urgentLow'),
  };
  const shares = rangeShares(REPORT_READINGS, CONSENSUS_THRESHOLDS);
  const statistics = glucoseStatistics(REPORT_READINGS, REPORT_SPAN);
  const rangeRows: RangeRow[] = RANGE_ORDER.map((range) => ({
    id: range,
    name: names[range],
    limits: limits[range],
    share: percent.format(shares[range]),
    target:
      CONSENSUS_TARGETS[range].kind === 'atLeast'
        ? t('catalog.prototype.report.targetAtLeast', {
            percent: percent.format(CONSENSUS_TARGETS[range].share),
          })
        : t('catalog.prototype.report.targetUnder', {
            percent: percent.format(CONSENSUS_TARGETS[range].share),
          }),
  }));

  const periods = [
    { id: '7-days', label: t('catalog.prototype.report.lastDays', { count: 7 }) },
    { id: DEFAULT_PERIOD, label: t('catalog.prototype.report.lastDays', { count: 14 }) },
    { id: '30-days', label: t('catalog.prototype.report.lastDays', { count: 30 }) },
    { id: '90-days', label: t('catalog.prototype.report.lastDays', { count: 90 }) },
    { id: 'custom', label: t('catalog.prototype.report.customPeriod') },
  ];

  const rangeColumns: TableColumn<RangeRow>[] = [
    { id: 'range', label: t('catalog.prototype.report.range'), cell: (row) => row.name },
    { id: 'limits', label: t('catalog.prototype.report.limits'), cell: (row) => row.limits },
    {
      id: 'share',
      label: t('catalog.prototype.report.share'),
      align: 'end',
      cell: (row) => row.share,
    },
    {
      id: 'target',
      label: t('catalog.prototype.report.target'),
      align: 'end',
      cell: (row) => row.target,
    },
  ];
  const dayColumns: TableColumn<ReportDay>[] = [
    { id: 'day', label: t('catalog.prototype.report.day'), cell: (row) => day.format(row.date) },
    {
      id: 'average',
      label: t('catalog.prototype.report.average'),
      cell: (row) => (
        <GlucoseValue mgdl={row.meanMgdl} unit={unit} thresholds={CONSENSUS_THRESHOLDS} />
      ),
    },
    {
      id: 'in-range',
      label: t('catalog.prototype.glucose.inRange'),
      align: 'end',
      cell: (row) => percent.format(row.inRange),
    },
    {
      id: 'lows',
      label: t('catalog.prototype.report.lowReadings'),
      align: 'end',
      cell: (row) => number.format(row.lowReadings),
    },
    {
      id: 'carbs',
      label: t('catalog.prototype.carbs'),
      align: 'end',
      cell: (row) =>
        t('catalog.prototype.amount', {
          amount: number.format(row.carbs),
          unit: t('common.unit.carbs'),
        }),
    },
    {
      id: 'insulin',
      label: t('catalog.prototype.insulin'),
      align: 'end',
      cell: (row) =>
        t('catalog.prototype.amount', {
          amount: number.format(row.insulin),
          unit: t('common.unit.insulin'),
        }),
    },
  ];

  return (
    <PrototypeShell current="reports" title={t('pages.reports.title')}>
      <Select
        label={t('catalog.prototype.report.period')}
        defaultValue={DEFAULT_PERIOD}
        data-testid="prototype-period"
        items={periods}
      />

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <div className="min-w-0 lg:col-span-2">
          <Card heading={t('catalog.prototype.report.timeInRanges')} landmark>
            <div className="flex flex-col gap-3">
              <Table
                aria-label={t('catalog.prototype.report.timeInRanges')}
                columns={rangeColumns}
                items={rangeRows}
                emptyState={<EmptyState title={t('catalog.prototype.report.empty')} />}
                data-testid="prototype-ranges-table"
              />
              <Text variant="small">{t('catalog.prototype.report.targetNote')}</Text>
            </div>
          </Card>
        </div>

        <Card heading={t('catalog.prototype.report.statistics')} landmark>
          <div className="flex flex-col gap-3">
            <div className="flex flex-col">
              <Text variant="muted">{t('catalog.prototype.report.average')}</Text>
              <GlucoseValue
                mgdl={statistics.meanMgdl}
                unit={unit}
                thresholds={CONSENSUS_THRESHOLDS}
                data-testid="prototype-average"
              />
            </div>
            <div className="flex flex-col">
              <Text variant="muted">{t('catalog.prototype.report.gmi')}</Text>
              <Text data-testid="prototype-gmi">
                {statistics.gmi === null
                  ? t('glucose.noReading')
                  : percentOneDecimal.format(statistics.gmi / 100)}
              </Text>
            </div>
            <div className="flex flex-col">
              <Text variant="muted">{t('catalog.prototype.report.variation')}</Text>
              <Text data-testid="prototype-variation">
                {statistics.variation === null
                  ? t('glucose.noReading')
                  : t('catalog.prototype.report.variationValue', {
                      percent: percent.format(statistics.variation),
                      target: percent.format(0.36),
                    })}
              </Text>
            </div>
            <div className="flex flex-col">
              <Text variant="muted">{t('catalog.prototype.report.coverage')}</Text>
              <Text data-testid="prototype-coverage">{percent.format(statistics.coverage)}</Text>
            </div>
          </div>
        </Card>
      </div>

      <Card heading={t('catalog.prototype.report.readings')} landmark>
        <GlucoseChart
          readings={REPORT_READINGS}
          start={REPORT_START}
          end={REPORT_END}
          initialSpan={REPORT_SPAN}
          unit={unit}
          thresholds={CONSENSUS_THRESHOLDS}
          label={t('catalog.prototype.report.chartLabel')}
          emptyState={<EmptyState title={t('catalog.prototype.report.empty')} />}
          data-testid="prototype-chart"
        />
      </Card>

      <Card heading={t('catalog.prototype.report.days')} landmark>
        <Table
          aria-label={t('catalog.prototype.report.days')}
          columns={dayColumns}
          items={REPORT_DAYS}
          emptyState={<EmptyState title={t('catalog.prototype.report.empty')} />}
          data-testid="prototype-days-table"
        />
      </Card>
    </PrototypeShell>
  );
}
