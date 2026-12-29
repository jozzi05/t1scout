// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useMemo, useState } from 'react';
import { useLocale } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { EmptyState } from '../EmptyState/EmptyState';
import { GlucoseValue } from '../GlucoseValue/GlucoseValue';
import { TrendArrow } from '../TrendArrow/TrendArrow';
import { Table, type SortDescriptor, type TableColumn } from './Table';

interface SampleReading {
  id: string;
  time: Date;
  mgdl: number;
  trend: string;
  noteKey:
    | 'catalog.sample.tableNoteWalk'
    | 'catalog.sample.tableNoteMeal'
    | 'catalog.sample.tableNoteNone'
    | 'catalog.sample.tableNoteLong';
  deviceKey: 'catalog.sample.tableDevicePump' | 'catalog.sample.tableDeviceSensor';
  sensorDays: number;
  battery: number;
  carbs: number;
  insulin: number;
}

const SAMPLE_READINGS: readonly SampleReading[] = [
  {
    id: 'r1',
    time: new Date('2026-12-21T08:00:00.000Z'),
    mgdl: 112,
    trend: 'Flat',
    noteKey: 'catalog.sample.tableNoteWalk',
    deviceKey: 'catalog.sample.tableDevicePump',
    sensorDays: 3,
    battery: 82,
    carbs: 0,
    insulin: 0.8,
  },
  {
    id: 'r2',
    time: new Date('2026-12-21T08:15:00.000Z'),
    mgdl: 128,
    trend: 'FortyFiveUp',
    noteKey: 'catalog.sample.tableNoteMeal',
    deviceKey: 'catalog.sample.tableDevicePump',
    sensorDays: 3,
    battery: 82,
    carbs: 45,
    insulin: 3.2,
  },
  {
    id: 'r3',
    time: new Date('2026-12-21T08:30:00.000Z'),
    mgdl: 146,
    trend: 'SingleUp',
    noteKey: 'catalog.sample.tableNoteNone',
    deviceKey: 'catalog.sample.tableDeviceSensor',
    sensorDays: 3,
    battery: 76,
    carbs: 0,
    insulin: 0,
  },
  {
    id: 'r4',
    time: new Date('2026-12-21T08:45:00.000Z'),
    mgdl: 134,
    trend: 'FortyFiveDown',
    noteKey: 'catalog.sample.tableNoteNone',
    deviceKey: 'catalog.sample.tableDevicePump',
    sensorDays: 3,
    battery: 81,
    carbs: 0,
    insulin: 0.8,
  },
  {
    id: 'r5',
    time: new Date('2026-12-21T09:00:00.000Z'),
    mgdl: 118,
    trend: 'Flat',
    noteKey: 'catalog.sample.tableNoteWalk',
    deviceKey: 'catalog.sample.tableDevicePump',
    sensorDays: 3,
    battery: 81,
    carbs: 0,
    insulin: 0,
  },
];

const LONG_TEXT_READINGS: readonly SampleReading[] = SAMPLE_READINGS.map((reading, index) =>
  index === 0 ? { ...reading, noteKey: 'catalog.sample.tableNoteLong' } : reading,
);

function formatTime(date: Date, locale: string): string {
  return new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit' }).format(date);
}

function formatNumber(value: number, locale: string, fractionDigits = 0): string {
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
  }).format(value);
}

function useReadingColumns(options: {
  unit: 'mg/dL' | 'mmol/L';
  many?: boolean;
}): readonly TableColumn<SampleReading>[] {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const { unit, many = false } = options;

  return useMemo(() => {
    const columns: TableColumn<SampleReading>[] = [
      {
        id: 'time',
        label: t('catalog.sample.tableTime'),
        allowsSorting: true,
        cell: (item) => formatTime(item.time, locale),
      },
      {
        id: 'glucose',
        label: t('catalog.sample.tableGlucose'),
        allowsSorting: true,
        align: 'end',
        cell: (item) => <GlucoseValue mgdl={item.mgdl} unit={unit} />,
      },
      {
        id: 'trend',
        label: t('catalog.sample.tableTrend'),
        cell: (item) => <TrendArrow direction={item.trend} />,
      },
      {
        id: 'note',
        label: t('catalog.sample.tableNote'),
        cell: (item) => t(item.noteKey),
      },
    ];

    if (many) {
      columns.push(
        {
          id: 'device',
          label: t('catalog.sample.tableDevice'),
          cell: (item) => t(item.deviceKey),
        },
        {
          id: 'sensor',
          label: t('catalog.sample.tableSensor'),
          align: 'end',
          cell: (item) => t('catalog.sample.tableSensorDays', { count: item.sensorDays }),
        },
        {
          id: 'battery',
          label: t('catalog.sample.tableBattery'),
          align: 'end',
          cell: (item) => t('catalog.sample.tableBatteryValue', { value: item.battery }),
        },
        {
          id: 'carbs',
          label: t('catalog.sample.tableCarbs'),
          align: 'end',
          cell: (item) =>
            t('field.valueWithUnit', {
              value: formatNumber(item.carbs, locale),
              unit: t('common.unit.carbs'),
            }),
        },
        {
          id: 'insulin',
          label: t('catalog.sample.tableInsulin'),
          align: 'end',
          cell: (item) =>
            t('field.valueWithUnit', {
              value: formatNumber(item.insulin, locale, 1),
              unit: t('common.unit.insulin'),
            }),
        },
      );
    }

    return columns;
  }, [locale, many, t, unit]);
}

function DefaultTable() {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit: 'mg/dL' });
  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={SAMPLE_READINGS}
      emptyState={<EmptyState title={t('catalog.sample.tableEmpty')} />}
    />
  );
}

function SortedTable() {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit: 'mg/dL' });
  const [sortDescriptor, setSortDescriptor] = useState<SortDescriptor>({
    column: 'glucose',
    direction: 'descending',
  });
  const items = useMemo(() => {
    const direction = sortDescriptor.direction === 'descending' ? -1 : 1;
    return [...SAMPLE_READINGS].sort((left, right) => {
      if (sortDescriptor.column === 'glucose') {
        return (left.mgdl - right.mgdl) * direction;
      }
      return (left.time.getTime() - right.time.getTime()) * direction;
    });
  }, [sortDescriptor]);

  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={items}
      sortDescriptor={sortDescriptor}
      onSortChange={setSortDescriptor}
      emptyState={<EmptyState title={t('catalog.sample.tableEmpty')} />}
    />
  );
}

function NumericAlignTable() {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit: 'mg/dL' });
  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={SAMPLE_READINGS}
      emptyState={<EmptyState title={t('catalog.sample.tableEmpty')} />}
    />
  );
}

function EmptyTable({ many = false }: { many?: boolean }) {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit: 'mg/dL', many });
  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={[]}
      emptyState={
        <EmptyState title={t('catalog.sample.tableEmpty')}>
          {t('catalog.sample.tableEmptyBody')}
        </EmptyState>
      }
    />
  );
}

function ManyColumnsTable() {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit: 'mg/dL', many: true });
  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={SAMPLE_READINGS}
      emptyState={<EmptyState title={t('catalog.sample.tableEmpty')} />}
    />
  );
}

function LongTextTable() {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit: 'mg/dL' });
  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={LONG_TEXT_READINGS}
      emptyState={<EmptyState title={t('catalog.sample.tableEmpty')} />}
    />
  );
}

function GlucoseUnitTable({ unit }: { unit: 'mg/dL' | 'mmol/L' }) {
  const { t } = useTranslation();
  const columns = useReadingColumns({ unit });
  return (
    <Table
      aria-label={t('catalog.sample.tableTitle')}
      columns={columns}
      items={SAMPLE_READINGS}
      emptyState={<EmptyState title={t('catalog.sample.tableEmpty')} />}
    />
  );
}

export default {
  name: 'Table',
  states: [
    { id: 'default', render: () => <DefaultTable /> },
    { id: 'sorted', render: () => <SortedTable /> },
    { id: 'numeric-align', render: () => <NumericAlignTable /> },
    { id: 'empty', render: () => <EmptyTable /> },
    { id: 'empty-many-columns', render: () => <EmptyTable many /> },
    { id: 'many-columns', render: () => <ManyColumnsTable /> },
    { id: 'long-text', render: () => <LongTextTable /> },
    { id: 'glucose-mgdl', render: () => <GlucoseUnitTable unit="mg/dL" /> },
    { id: 'glucose-mmol', render: () => <GlucoseUnitTable unit="mmol/L" /> },
  ],
} satisfies CatalogEntry;
