import { useTranslation } from 'react-i18next';

import { Alert } from '../../../components/Alert/Alert';
import { Button } from '../../../components/Button/Button';
import { Card } from '../../../components/Card/Card';
import { EmptyState } from '../../../components/EmptyState/EmptyState';
import { GlucoseChart } from '../../../components/GlucoseChart/GlucoseChart';
import { HOUR_MS, MINUTE_MS, type ChartTreatment } from '../../../components/GlucoseChart/model';
import { GlucoseValue } from '../../../components/GlucoseValue/GlucoseValue';
import { Link } from '../../../components/Link/Link';
import { Pill } from '../../../components/Pill/Pill';
import { Text } from '../../../components/Text/Text';
import { TimeAgo } from '../../../components/TimeAgo/TimeAgo';
import { TrendArrow } from '../../../components/TrendArrow/TrendArrow';
import {
  DEFAULT_THRESHOLDS,
  formatDelta,
  readGlucose,
  type GlucoseUnit,
} from '../../../glucose/format';
import {
  GLUCOSE_SCENARIOS,
  latestReadings,
  rangeShares,
  treatmentTotals,
  type GlucoseScenarioId,
} from '../data';
import { prototypeHref } from '../prototypeHref';
import { PrototypeShell } from '../PrototypeShell';

export interface GlucoseScreenProps {
  scenario?: GlucoseScenarioId;
  unit?: GlucoseUnit;
}

/**
 * Design prototype of the main screen: the current value first, then what the last hours looked like.
 * The value, trend, change and age in the header are those of the last reading the chart gets.
 */
export function GlucoseScreen({ scenario = 'default', unit = 'mg/dL' }: GlucoseScreenProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const { readings, treatments, start, end, now, isStale } = GLUCOSE_SCENARIOS[scenario];
  const { current, previous } = latestReadings(readings);
  // Device values, trend and change describe the present: they are left out when the data is old or missing.
  const isLive = current !== null && !isStale;
  const unitText = unit === 'mmol/L' ? t('common.unit.mmol') : t('common.unit.mgdl');
  const delta = formatDelta(current?.mgdl, previous?.mgdl, unit, locale);
  const value = readGlucose(current?.mgdl, unit, locale);
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  const percent = new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 });
  const totals = treatmentTotals(treatments);
  const inRange = rangeShares(readings, DEFAULT_THRESHOLDS)['in-range'];
  // Whole minutes since the last reading, for the alarm and stale texts (the header shows it with TimeAgo).
  const ageMinutes = current === null ? 0 : Math.round((now - current.at) / MINUTE_MS);
  const chartTreatments: ChartTreatment[] = treatments.map(({ id, at, carbs, insulin, note }) => ({
    id,
    at,
    ...(carbs === undefined ? {} : { carbs }),
    ...(insulin === undefined ? {} : { insulin }),
    ...(note === undefined ? {} : { notes: t(`catalog.prototype.treatments.sampleNote.${note}`) }),
  }));

  return (
    <PrototypeShell
      current="dashboard"
      title={t('pages.dashboard.title')}
      action={
        <Link href={prototypeHref('treatments')} data-testid="prototype-add-treatment">
          {t('catalog.prototype.addTreatment')}
        </Link>
      }
    >
      {scenario === 'urgent-low' && value.kind === 'value' && (
        <Alert
          tone="critical"
          data-testid="prototype-alarm"
          title={t('catalog.prototype.glucose.alarmTitle')}
          action={
            <div className="flex flex-wrap gap-2">
              <Button variant="secondary" data-testid="prototype-alarm-acknowledge">
                {t('catalog.prototype.glucose.acknowledge')}
              </Button>
              <Button variant="secondary" data-testid="prototype-alarm-snooze">
                {t('catalog.prototype.glucose.snooze')}
              </Button>
            </div>
          }
        >
          {t('catalog.prototype.glucose.alarmBody', {
            value: value.text,
            unit: unitText,
            count: ageMinutes,
          })}
        </Alert>
      )}
      {isStale && (
        <Alert
          tone="warning"
          data-testid="prototype-stale"
          title={t('catalog.prototype.glucose.staleTitle', { count: ageMinutes })}
        >
          {t('catalog.prototype.glucose.staleBody')}
        </Alert>
      )}
      {current === null && (
        <Alert
          tone="warning"
          data-testid="prototype-no-data"
          title={t('catalog.prototype.glucose.noDataTitle')}
        >
          {t('catalog.prototype.glucose.noDataBody')}
        </Alert>
      )}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <Card heading={t('catalog.prototype.glucose.now')} landmark data-testid="prototype-now">
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-3">
              <GlucoseValue
                mgdl={current?.mgdl ?? null}
                unit={unit}
                isStale={isStale}
                size="lg"
                data-testid="prototype-current"
              />
              {isLive && <TrendArrow direction={current.direction} data-testid="prototype-trend" />}
            </div>
            {current !== null && (
              <div className="flex flex-wrap gap-x-3">
                {isLive && delta.kind === 'value' && (
                  <Text as="span" data-testid="prototype-delta">
                    {t('catalog.prototype.glucose.delta', { delta: delta.text, unit: unitText })}
                  </Text>
                )}
                <Text as="span" variant="muted">
                  <TimeAgo date={current.at} now={new Date(now)} data-testid="prototype-age" />
                </Text>
              </div>
            )}
            {isLive && (
              <div className="flex flex-wrap gap-2" data-testid="prototype-devices">
                <Pill label={t('catalog.prototype.glucose.iob')}>
                  {t('catalog.prototype.amount', {
                    amount: number.format(2.4),
                    unit: t('common.unit.insulin'),
                  })}
                </Pill>
                <Pill label={t('catalog.prototype.glucose.cob')}>
                  {t('catalog.prototype.amount', {
                    amount: number.format(18),
                    unit: t('common.unit.carbs'),
                  })}
                </Pill>
                <Pill label={t('catalog.prototype.glucose.pumpBattery')}>
                  {percent.format(0.78)}
                </Pill>
                <Pill label={t('catalog.prototype.glucose.sensorAge')}>
                  {t('catalog.prototype.days', { count: 6 })}
                </Pill>
              </div>
            )}
          </div>
        </Card>

        <div className="min-w-0 lg:col-span-2">
          <Card heading={t('catalog.prototype.glucose.lastHours')} landmark>
            <GlucoseChart
              readings={readings}
              treatments={chartTreatments}
              start={start}
              end={end}
              now={now}
              initialSpan={3 * HOUR_MS}
              unit={unit}
              isStale={isStale}
              label={t('catalog.prototype.glucose.chartLabel')}
              emptyState={<EmptyState title={t('catalog.prototype.glucose.chartEmpty')} />}
              data-testid="prototype-chart"
            />
          </Card>
        </div>
      </div>

      {current !== null && (
        <Card heading={t('catalog.prototype.glucose.today')} landmark data-testid="prototype-today">
          <div className="flex flex-wrap gap-2">
            <Pill label={t('catalog.prototype.glucose.inRange')}>{percent.format(inRange)}</Pill>
            <Pill label={t('catalog.prototype.carbs')}>
              {t('catalog.prototype.amount', {
                amount: number.format(totals.carbs),
                unit: t('common.unit.carbs'),
              })}
            </Pill>
            <Pill label={t('catalog.prototype.insulin')}>
              {t('catalog.prototype.amount', {
                amount: number.format(totals.insulin),
                unit: t('common.unit.insulin'),
              })}
            </Pill>
          </div>
        </Card>
      )}
    </PrototypeShell>
  );
}
