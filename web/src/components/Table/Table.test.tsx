import { useState } from 'react';
import { describe, expect, test, vi } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { EmptyState } from '../EmptyState/EmptyState';
import { GlucoseValue } from '../GlucoseValue/GlucoseValue';
import { GlucoseValueObject } from '../GlucoseValue/GlucoseValue.po';
import { TrendArrow } from '../TrendArrow/TrendArrow';
import { TrendArrowObject } from '../TrendArrow/TrendArrow.po';
import { Table, type SortDescriptor, type TableColumn } from './Table';
import { TableObject } from './Table.po';

interface SampleRow {
  id: string;
  time: string;
  glucose: string;
  note: string;
}

interface ReadingRow {
  id: string;
  time: string;
  mgdl: number;
  trend: string;
  note: string;
  device: string;
  sensorDays: number;
  battery: number;
  carbs: number;
  insulin: string;
}

const ROWS: readonly SampleRow[] = [
  { id: 'r1', time: '08:00', glucose: '112', note: en('catalog.sample.tableNoteWalk') },
  { id: 'r2', time: '08:15', glucose: '146', note: en('catalog.sample.tableNoteMeal') },
  { id: 'r3', time: '08:30', glucose: '98', note: en('catalog.sample.tableNoteNone') },
  { id: 'r4', time: '08:45', glucose: '134', note: en('catalog.sample.tableNoteNone') },
  { id: 'r5', time: '09:00', glucose: '118', note: en('catalog.sample.tableNoteWalk') },
];

const ROWS_GLUCOSE_ASC: readonly SampleRow[] = [
  { id: 'r3', time: '08:30', glucose: '98', note: en('catalog.sample.tableNoteNone') },
  { id: 'r1', time: '08:00', glucose: '112', note: en('catalog.sample.tableNoteWalk') },
  { id: 'r5', time: '09:00', glucose: '118', note: en('catalog.sample.tableNoteWalk') },
  { id: 'r4', time: '08:45', glucose: '134', note: en('catalog.sample.tableNoteNone') },
  { id: 'r2', time: '08:15', glucose: '146', note: en('catalog.sample.tableNoteMeal') },
];

const ROWS_GLUCOSE_DESC: readonly SampleRow[] = [
  { id: 'r2', time: '08:15', glucose: '146', note: en('catalog.sample.tableNoteMeal') },
  { id: 'r4', time: '08:45', glucose: '134', note: en('catalog.sample.tableNoteNone') },
  { id: 'r5', time: '09:00', glucose: '118', note: en('catalog.sample.tableNoteWalk') },
  { id: 'r1', time: '08:00', glucose: '112', note: en('catalog.sample.tableNoteWalk') },
  { id: 'r3', time: '08:30', glucose: '98', note: en('catalog.sample.tableNoteNone') },
];

const COLUMNS: readonly TableColumn<SampleRow>[] = [
  {
    id: 'time',
    label: en('catalog.sample.tableTime'),
    allowsSorting: true,
    cell: (item) => item.time,
  },
  {
    id: 'glucose',
    label: en('catalog.sample.tableGlucose'),
    allowsSorting: true,
    align: 'end',
    cell: (item) => item.glucose,
  },
  {
    id: 'note',
    label: en('catalog.sample.tableNote'),
    cell: (item) => item.note,
  },
];

const MANY_COLUMNS: readonly TableColumn<SampleRow>[] = [
  ...COLUMNS,
  {
    id: 'device',
    label: en('catalog.sample.tableDevice'),
    cell: () => en('catalog.sample.tableDevicePump'),
  },
  {
    id: 'sensor',
    label: en('catalog.sample.tableSensor'),
    align: 'end',
    cell: () => en('catalog.sample.tableSensorDays', { count: 3 }),
  },
  {
    id: 'battery',
    label: en('catalog.sample.tableBattery'),
    align: 'end',
    cell: () => en('catalog.sample.tableBatteryValue', { value: 82 }),
  },
  {
    id: 'carbs',
    label: en('catalog.sample.tableCarbs'),
    align: 'end',
    cell: () =>
      en('field.valueWithUnit', {
        value: new Intl.NumberFormat('en').format(0),
        unit: en('common.unit.carbs'),
      }),
  },
];

const LONG_ROWS: readonly SampleRow[] = [
  { id: 'r1', time: '08:00', glucose: '112', note: en('catalog.sample.tableNoteLong') },
  { id: 'r2', time: '08:15', glucose: '146', note: en('catalog.sample.tableNoteMeal') },
  { id: 'r3', time: '08:30', glucose: '98', note: en('catalog.sample.tableNoteNone') },
  { id: 'r4', time: '08:45', glucose: '134', note: en('catalog.sample.tableNoteNone') },
  { id: 'r5', time: '09:00', glucose: '118', note: en('catalog.sample.tableNoteWalk') },
];

const TABLE_NAME = en('catalog.sample.tableTitle');
const EMPTY_TEXT = en('catalog.sample.tableEmpty');
const EMPTY_BODY = en('catalog.sample.tableEmptyBody');
const EMPTY_STATE = <EmptyState title={EMPTY_TEXT} />;

function sampleTime(iso: string): string {
  return new Intl.DateTimeFormat('en', { hour: '2-digit', minute: '2-digit' }).format(
    new Date(iso),
  );
}

function catalogReadings(): readonly ReadingRow[] {
  return [
    {
      id: 'r1',
      time: sampleTime('2026-12-21T08:00:00.000Z'),
      mgdl: 112,
      trend: 'Flat',
      note: en('catalog.sample.tableNoteWalk'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 82,
      carbs: 0,
      insulin: '0.8',
    },
    {
      id: 'r2',
      time: sampleTime('2026-12-21T08:15:00.000Z'),
      mgdl: 128,
      trend: 'FortyFiveUp',
      note: en('catalog.sample.tableNoteMeal'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 82,
      carbs: 45,
      insulin: '3.2',
    },
    {
      id: 'r3',
      time: sampleTime('2026-12-21T08:30:00.000Z'),
      mgdl: 146,
      trend: 'SingleUp',
      note: en('catalog.sample.tableNoteNone'),
      device: en('catalog.sample.tableDeviceSensor'),
      sensorDays: 3,
      battery: 76,
      carbs: 0,
      insulin: '0.0',
    },
    {
      id: 'r4',
      time: sampleTime('2026-12-21T08:45:00.000Z'),
      mgdl: 134,
      trend: 'FortyFiveDown',
      note: en('catalog.sample.tableNoteNone'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 81,
      carbs: 0,
      insulin: '0.8',
    },
    {
      id: 'r5',
      time: sampleTime('2026-12-21T09:00:00.000Z'),
      mgdl: 118,
      trend: 'Flat',
      note: en('catalog.sample.tableNoteWalk'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 81,
      carbs: 0,
      insulin: '0.0',
    },
  ];
}

function catalogReadingsSortedByGlucoseDesc(): readonly ReadingRow[] {
  return [
    {
      id: 'r3',
      time: sampleTime('2026-12-21T08:30:00.000Z'),
      mgdl: 146,
      trend: 'SingleUp',
      note: en('catalog.sample.tableNoteNone'),
      device: en('catalog.sample.tableDeviceSensor'),
      sensorDays: 3,
      battery: 76,
      carbs: 0,
      insulin: '0.0',
    },
    {
      id: 'r4',
      time: sampleTime('2026-12-21T08:45:00.000Z'),
      mgdl: 134,
      trend: 'FortyFiveDown',
      note: en('catalog.sample.tableNoteNone'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 81,
      carbs: 0,
      insulin: '0.8',
    },
    {
      id: 'r2',
      time: sampleTime('2026-12-21T08:15:00.000Z'),
      mgdl: 128,
      trend: 'FortyFiveUp',
      note: en('catalog.sample.tableNoteMeal'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 82,
      carbs: 45,
      insulin: '3.2',
    },
    {
      id: 'r5',
      time: sampleTime('2026-12-21T09:00:00.000Z'),
      mgdl: 118,
      trend: 'Flat',
      note: en('catalog.sample.tableNoteWalk'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 81,
      carbs: 0,
      insulin: '0.0',
    },
    {
      id: 'r1',
      time: sampleTime('2026-12-21T08:00:00.000Z'),
      mgdl: 112,
      trend: 'Flat',
      note: en('catalog.sample.tableNoteWalk'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 82,
      carbs: 0,
      insulin: '0.8',
    },
  ];
}

function catalogReadingsLongNote(): readonly ReadingRow[] {
  return [
    {
      id: 'r1',
      time: sampleTime('2026-12-21T08:00:00.000Z'),
      mgdl: 112,
      trend: 'Flat',
      note: en('catalog.sample.tableNoteLong'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 82,
      carbs: 0,
      insulin: '0.8',
    },
    {
      id: 'r2',
      time: sampleTime('2026-12-21T08:15:00.000Z'),
      mgdl: 128,
      trend: 'FortyFiveUp',
      note: en('catalog.sample.tableNoteMeal'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 82,
      carbs: 45,
      insulin: '3.2',
    },
    {
      id: 'r3',
      time: sampleTime('2026-12-21T08:30:00.000Z'),
      mgdl: 146,
      trend: 'SingleUp',
      note: en('catalog.sample.tableNoteNone'),
      device: en('catalog.sample.tableDeviceSensor'),
      sensorDays: 3,
      battery: 76,
      carbs: 0,
      insulin: '0.0',
    },
    {
      id: 'r4',
      time: sampleTime('2026-12-21T08:45:00.000Z'),
      mgdl: 134,
      trend: 'FortyFiveDown',
      note: en('catalog.sample.tableNoteNone'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 81,
      carbs: 0,
      insulin: '0.8',
    },
    {
      id: 'r5',
      time: sampleTime('2026-12-21T09:00:00.000Z'),
      mgdl: 118,
      trend: 'Flat',
      note: en('catalog.sample.tableNoteWalk'),
      device: en('catalog.sample.tableDevicePump'),
      sensorDays: 3,
      battery: 81,
      carbs: 0,
      insulin: '0.0',
    },
  ];
}

function readingColumns(unit: 'mg/dL' | 'mmol/L'): readonly TableColumn<ReadingRow>[] {
  return [
    {
      id: 'time',
      label: en('catalog.sample.tableTime'),
      allowsSorting: true,
      cell: (item) => item.time,
    },
    {
      id: 'glucose',
      label: en('catalog.sample.tableGlucose'),
      allowsSorting: true,
      align: 'end',
      cell: (item) => (
        <GlucoseValue mgdl={item.mgdl} unit={unit} data-testid={`glucose-${item.id}`} />
      ),
    },
    {
      id: 'trend',
      label: en('catalog.sample.tableTrend'),
      cell: (item) => <TrendArrow direction={item.trend} data-testid={`trend-${item.id}`} />,
    },
    {
      id: 'note',
      label: en('catalog.sample.tableNote'),
      cell: (item) => item.note,
    },
  ];
}

function manyReadingColumns(unit: 'mg/dL' | 'mmol/L'): readonly TableColumn<ReadingRow>[] {
  return [
    ...readingColumns(unit),
    {
      id: 'device',
      label: en('catalog.sample.tableDevice'),
      cell: (item) => item.device,
    },
    {
      id: 'sensor',
      label: en('catalog.sample.tableSensor'),
      align: 'end',
      cell: (item) => en('catalog.sample.tableSensorDays', { count: item.sensorDays }),
    },
    {
      id: 'battery',
      label: en('catalog.sample.tableBattery'),
      align: 'end',
      cell: (item) => en('catalog.sample.tableBatteryValue', { value: item.battery }),
    },
    {
      id: 'carbs',
      label: en('catalog.sample.tableCarbs'),
      align: 'end',
      cell: (item) =>
        en('field.valueWithUnit', {
          value: new Intl.NumberFormat('en').format(item.carbs),
          unit: en('common.unit.carbs'),
        }),
    },
    {
      id: 'insulin',
      label: en('catalog.sample.tableInsulin'),
      align: 'end',
      cell: (item) =>
        en('field.valueWithUnit', {
          value: item.insulin,
          unit: en('common.unit.insulin'),
        }),
    },
  ];
}

function findTable(locator: Parameters<typeof TableObject.find>[0]) {
  return TableObject.find(locator, { name: TABLE_NAME, rowHeaderColumnId: 'time' });
}

function SortHarness({
  columns = COLUMNS,
  onSortChange,
}: {
  columns?: readonly TableColumn<SampleRow>[];
  onSortChange?: (descriptor: SortDescriptor) => void;
}) {
  const [sortDescriptor, setSortDescriptor] = useState<SortDescriptor | undefined>(undefined);
  const itemsBySort: Record<'none' | 'ascending' | 'descending', readonly SampleRow[]> = {
    none: ROWS,
    ascending: ROWS_GLUCOSE_ASC,
    descending: ROWS_GLUCOSE_DESC,
  };
  const items = itemsBySort[sortDescriptor?.direction ?? 'none'];

  return (
    <Table
      aria-label={TABLE_NAME}
      columns={columns}
      items={items}
      {...(sortDescriptor !== undefined ? { sortDescriptor } : {})}
      onSortChange={(descriptor) => {
        onSortChange?.(descriptor);
        setSortDescriptor(descriptor);
      }}
      emptyState={EMPTY_STATE}
    />
  );
}

describe('Table', () => {
  test('renders default state accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mg/dL')}
        items={catalogReadings()}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders sorted state with aria-sort on the glucose column', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mg/dL')}
        items={catalogReadingsSortedByGlucoseDesc()}
        sortDescriptor={{ column: 'glucose', direction: 'descending' }}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.column('glucose').expectSort('descending');
    await table.expectSortDescription(en('catalog.sample.tableGlucose'), 'descending');
    await table.expectRowOrder(['r3', 'r4', 'r2', 'r5', 'r1']);
    await table.expectRowHeader('r3', sampleTime('2026-12-21T08:30:00.000Z'));
    await GlucoseValueObject.find(locator.getByTestId('table-row-r3'), {
      testId: 'glucose-r3',
      name: en('glucose.valueLabel', {
        value: '146',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r4'), {
      testId: 'glucose-r4',
      name: en('glucose.valueLabel', {
        value: '134',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r2'), {
      testId: 'glucose-r2',
      name: en('glucose.valueLabel', {
        value: '128',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r5'), {
      testId: 'glucose-r5',
      name: en('glucose.valueLabel', {
        value: '118',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r1'), {
      testId: 'glucose-r1',
      name: en('glucose.valueLabel', {
        value: '112',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders numeric-align state accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mg/dL')}
        items={catalogReadings()}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('empty: renders EmptyState with title and body in a row header and keeps the table name', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mg/dL')}
        items={[]}
        emptyState={<EmptyState title={EMPTY_TEXT}>{EMPTY_BODY}</EmptyState>}
      />,
    );

    const table = findTable(locator);
    const empty = table.emptyState();
    await table.expectAccessible();
    await table.expectEmptyRow();
    await empty.expectAccessible();
    await empty.expectTitle(EMPTY_TEXT);
    await empty.expectBody(EMPTY_BODY);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('empty-many-columns: renders EmptyState with title and body readable in the viewport', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={manyReadingColumns('mg/dL')}
        items={[]}
        emptyState={<EmptyState title={EMPTY_TEXT}>{EMPTY_BODY}</EmptyState>}
      />,
    );

    const table = findTable(locator);
    const empty = table.emptyState();
    await table.expectAccessible();
    await table.expectEmptyRow();
    await empty.expectAccessible();
    await empty.expectTitle(EMPTY_TEXT);
    await empty.expectBody(EMPTY_BODY);
    await empty.expectTitleInViewport();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders many-columns state accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={manyReadingColumns('mg/dL')}
        items={catalogReadings()}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.column('insulin').expectName(en('catalog.sample.tableInsulin'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders long-text state accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mg/dL')}
        items={catalogReadingsLongNote()}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.expectCellText('r1', 'note', en('catalog.sample.tableNoteLong'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders rows (mg/dL)', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mg/dL')}
        items={catalogReadings()}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.expectRowOrder(['r1', 'r2', 'r3', 'r4', 'r5']);
    await table.expectRowHeader('r1', sampleTime('2026-12-21T08:00:00.000Z'));
    await table.expectRowHeader('r2', sampleTime('2026-12-21T08:15:00.000Z'));
    await table.expectRowHeader('r3', sampleTime('2026-12-21T08:30:00.000Z'));
    await table.expectRowHeader('r4', sampleTime('2026-12-21T08:45:00.000Z'));
    await table.expectRowHeader('r5', sampleTime('2026-12-21T09:00:00.000Z'));
    await GlucoseValueObject.find(locator.getByTestId('table-row-r1'), {
      testId: 'glucose-r1',
      name: en('glucose.valueLabel', {
        value: '112',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r2'), {
      testId: 'glucose-r2',
      name: en('glucose.valueLabel', {
        value: '128',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r3'), {
      testId: 'glucose-r3',
      name: en('glucose.valueLabel', {
        value: '146',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r4'), {
      testId: 'glucose-r4',
      name: en('glucose.valueLabel', {
        value: '134',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r5'), {
      testId: 'glucose-r5',
      name: en('glucose.valueLabel', {
        value: '118',
        unit: en('common.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await TrendArrowObject.find(locator.getByTestId('table-row-r1'), {
      testId: 'trend-r1',
      name: en('glucose.direction.Flat'),
    }).expectAccessible();
    await table.expectCellText('r1', 'note', en('catalog.sample.tableNoteWalk'));
    await table.expectCellText('r2', 'note', en('catalog.sample.tableNoteMeal'));

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders rows (mmol/L)', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={readingColumns('mmol/L')}
        items={catalogReadings()}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.expectRowOrder(['r1', 'r2', 'r3', 'r4', 'r5']);
    await table.expectRowHeader('r1', sampleTime('2026-12-21T08:00:00.000Z'));
    await GlucoseValueObject.find(locator.getByTestId('table-row-r1'), {
      testId: 'glucose-r1',
      name: en('glucose.valueLabel', {
        value: '6.2',
        unit: en('common.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r2'), {
      testId: 'glucose-r2',
      name: en('glucose.valueLabel', {
        value: '7.1',
        unit: en('common.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r3'), {
      testId: 'glucose-r3',
      name: en('glucose.valueLabel', {
        value: '8.1',
        unit: en('common.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r4'), {
      testId: 'glucose-r4',
      name: en('glucose.valueLabel', {
        value: '7.4',
        unit: en('common.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await GlucoseValueObject.find(locator.getByTestId('table-row-r5'), {
      testId: 'glucose-r5',
      name: en('glucose.valueLabel', {
        value: '6.5',
        unit: en('common.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    }).expectAccessible();
    await table.expectCellText('r1', 'note', en('catalog.sample.tableNoteWalk'));

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T1 renders a named grid with labelled headers, given row order and row headers', async () => {
    const { container, locator } = await renderWithProviders(
      <Table aria-label={TABLE_NAME} columns={COLUMNS} items={ROWS} emptyState={EMPTY_STATE} />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.column('time').expectName(en('catalog.sample.tableTime'));
    await table.column('glucose').expectName(en('catalog.sample.tableGlucose'));
    await table.column('note').expectName(en('catalog.sample.tableNote'));
    await table.expectRowOrder(['r1', 'r2', 'r3', 'r4', 'r5']);
    await table.expectRowHeader('r1', '08:00');
    await table.expectRowHeader('r2', '08:15');
    await table.expectCellRole('r1', 'glucose', 'gridcell');
    await table.expectCellText('r1', 'glucose', '112');
    await table.expectCellText('r2', 'note', en('catalog.sample.tableNoteMeal'));

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T2 sorts by pointer and ignores a non-sortable header', async () => {
    const onSortChange = vi.fn();
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={COLUMNS}
        items={ROWS}
        onSortChange={onSortChange}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.column('glucose').pressSort();
    expect(onSortChange).toHaveBeenCalledTimes(1);
    expect(onSortChange).toHaveBeenCalledWith({ column: 'glucose', direction: 'ascending' });

    await table.column('note').pressSort();
    expect(onSortChange).toHaveBeenCalledTimes(1);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T2 asks for descending on the next press of an ascending column', async () => {
    const onSortChange = vi.fn();
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={COLUMNS}
        items={ROWS}
        sortDescriptor={{ column: 'glucose', direction: 'ascending' }}
        onSortChange={onSortChange}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.column('glucose').pressSort();
    expect(onSortChange).toHaveBeenCalledTimes(1);
    expect(onSortChange).toHaveBeenCalledWith({ column: 'glucose', direction: 'descending' });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T3 sorts from the keyboard with Enter', async () => {
    const onSortChange = vi.fn();
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-table" variant="quiet">
          {en('common.action.close')}
        </Button>
        <Table
          aria-label={TABLE_NAME}
          columns={COLUMNS}
          items={ROWS}
          onSortChange={onSortChange}
          emptyState={EMPTY_STATE}
        />
      </div>,
    );

    const table = findTable(locator);
    const before = ButtonObject.find(locator, {
      testId: 'before-table',
      name: en('common.action.close'),
    });
    await before.expectAccessible();
    await before.press();
    await table.tab();
    await table.expectRowFocused('r1');
    await table.pressKey('{ArrowUp}');
    await table.expectHeaderFocused('time');
    await table.pressKey('{ArrowRight}');
    await table.expectHeaderFocused('glucose');
    await table.pressKey('{Enter}');
    expect(onSortChange).toHaveBeenCalledTimes(1);
    expect(onSortChange).toHaveBeenCalledWith({ column: 'glucose', direction: 'ascending' });

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T3 sorts from the keyboard with Space', async () => {
    const onSortChange = vi.fn();
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-table" variant="quiet">
          {en('common.action.close')}
        </Button>
        <Table
          aria-label={TABLE_NAME}
          columns={COLUMNS}
          items={ROWS}
          onSortChange={onSortChange}
          emptyState={EMPTY_STATE}
        />
      </div>,
    );

    const table = findTable(locator);
    const before = ButtonObject.find(locator, {
      testId: 'before-table',
      name: en('common.action.close'),
    });
    await before.expectAccessible();
    await before.press();
    await table.tab();
    await table.expectRowFocused('r1');
    await table.pressKey('{ArrowUp}');
    await table.pressKey('{ArrowRight}');
    await table.expectHeaderFocused('glucose');
    await table.pressKey(' ');
    expect(onSortChange).toHaveBeenCalledTimes(1);
    expect(onSortChange).toHaveBeenCalledWith({ column: 'glucose', direction: 'ascending' });

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T4 reflects aria-sort and keeps header names equal to their labels', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={COLUMNS}
        items={ROWS}
        sortDescriptor={{ column: 'glucose', direction: 'ascending' }}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.column('time').expectName(en('catalog.sample.tableTime'));
    await table.column('glucose').expectName(en('catalog.sample.tableGlucose'));
    await table.column('note').expectName(en('catalog.sample.tableNote'));
    await table.column('glucose').expectSort('ascending');
    await table.column('time').expectSort('none');
    await table.column('note').expectSort('absent');
    await table.column('time').expectSortMark();
    await table.column('glucose').expectSortMark();
    await table.column('note').expectNoSortMark();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T4 shows descending aria-sort on the sorted column', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={COLUMNS}
        items={ROWS}
        sortDescriptor={{ column: 'glucose', direction: 'descending' }}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.column('glucose').expectSort('descending');
    await table.column('time').expectSort('none');
    await table.column('glucose').expectName(en('catalog.sample.tableGlucose'));

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T4b announces the sorted column by its label', async () => {
    const onSortChange = vi.fn();
    const { container, locator } = await renderWithProviders(
      <SortHarness onSortChange={onSortChange} />,
    );

    const table = findTable(locator);
    await table.column('glucose').pressSort();
    expect(onSortChange).toHaveBeenCalledWith({ column: 'glucose', direction: 'ascending' });
    await table.expectSortDescription(en('catalog.sample.tableGlucose'), 'ascending');

    await table.column('glucose').pressSort();
    await table.expectSortDescription(en('catalog.sample.tableGlucose'), 'descending');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T5 re-sorts rows in both directions from a stateful harness', async () => {
    const { container, locator } = await renderWithProviders(<SortHarness />);
    const table = findTable(locator);

    await table.expectRowOrder(['r1', 'r2', 'r3', 'r4', 'r5']);
    await table.expectCellText('r1', 'glucose', '112');
    await table.expectCellText('r2', 'glucose', '146');
    await table.expectCellText('r3', 'glucose', '98');
    await table.expectCellText('r4', 'glucose', '134');
    await table.expectCellText('r5', 'glucose', '118');

    await table.column('glucose').pressSort();
    await table.expectRowOrder(['r3', 'r1', 'r5', 'r4', 'r2']);
    await table.column('glucose').expectSort('ascending');
    await table.expectCellText('r3', 'glucose', '98');
    await table.expectCellText('r1', 'glucose', '112');
    await table.expectCellText('r5', 'glucose', '118');
    await table.expectCellText('r4', 'glucose', '134');
    await table.expectCellText('r2', 'glucose', '146');

    await table.column('glucose').pressSort();
    await table.expectRowOrder(['r2', 'r4', 'r5', 'r1', 'r3']);
    await table.column('glucose').expectSort('descending');
    await table.expectCellText('r2', 'glucose', '146');
    await table.expectCellText('r4', 'glucose', '134');
    await table.expectCellText('r5', 'glucose', '118');
    await table.expectCellText('r1', 'glucose', '112');
    await table.expectCellText('r3', 'glucose', '98');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T6 uses one Tab stop and arrow keys to move focus without trapping', async () => {
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-table" variant="quiet">
          {en('common.action.close')}
        </Button>
        <Table aria-label={TABLE_NAME} columns={COLUMNS} items={ROWS} emptyState={EMPTY_STATE} />
        <Button data-testid="after-table" variant="quiet">
          {en('common.action.save')}
        </Button>
      </div>,
    );

    const table = findTable(locator);
    const before = ButtonObject.find(locator, {
      testId: 'before-table',
      name: en('common.action.close'),
    });
    const after = ButtonObject.find(locator, {
      testId: 'after-table',
      name: en('common.action.save'),
    });

    await before.expectAccessible();
    await after.expectAccessible();
    await before.press();
    await table.tab();
    await table.expectRowFocused('r1');
    await screenshot();

    await table.pressKey('{ArrowRight}');
    await table.expectCellFocused('r1', 'time');
    await screenshot();
    await table.pressKey('{ArrowRight}');
    await table.expectCellFocused('r1', 'glucose');
    await table.pressKey('{ArrowDown}');
    await table.expectCellFocused('r2', 'glucose');
    await table.pressKey('{ArrowLeft}');
    await table.expectCellFocused('r2', 'time');

    await table.tab();
    await after.expectFocused();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T8 keeps many columns usable at phone width and can focus the last cell', async () => {
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-table" variant="quiet">
          {en('common.action.close')}
        </Button>
        <Table
          aria-label={TABLE_NAME}
          columns={MANY_COLUMNS}
          items={ROWS}
          emptyState={EMPTY_STATE}
        />
      </div>,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await expectNoAxeViolations(container);

    const before = ButtonObject.find(locator, {
      testId: 'before-table',
      name: en('common.action.close'),
    });
    await before.expectAccessible();
    await before.press();
    await table.tab();
    await table.expectRowFocused('r1');
    await table.pressKey('{ArrowRight}');
    await table.expectCellFocused('r1', 'time');
    await screenshot();

    await table.pressKey('{ArrowRight}');
    await table.pressKey('{ArrowRight}');
    await table.pressKey('{ArrowRight}');
    await table.pressKey('{ArrowRight}');
    await table.pressKey('{ArrowRight}');
    await table.pressKey('{ArrowRight}');
    await table.expectCellFocused('r1', 'carbs');
    await table.expectCellInViewport('r1', 'carbs');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('T10 shows long cell text in full', async () => {
    const { container, locator } = await renderWithProviders(
      <Table
        aria-label={TABLE_NAME}
        columns={COLUMNS}
        items={LONG_ROWS}
        emptyState={EMPTY_STATE}
      />,
    );

    const table = findTable(locator);
    await table.expectAccessible();
    await table.expectCellText('r1', 'note', en('catalog.sample.tableNoteLong'));

    await expectNoAxeViolations(container);
    await screenshot();
  });
});
