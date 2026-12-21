import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { GlucoseValue } from './GlucoseValue';
import glucoseValueCatalog from './GlucoseValue.catalog';
import { GlucoseValueObject } from './GlucoseValue.po';

function expectedStateName(stateId: string): string {
  switch (stateId) {
    case 'urgent-low-mgdl':
      return en('glucose.valueLabel', {
        value: '48',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.urgentLow'),
      });
    case 'low-mgdl':
      return en('glucose.valueLabel', {
        value: '68',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.low'),
      });
    case 'in-range-mgdl':
      return en('glucose.valueLabel', {
        value: '112',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.inRange'),
      });
    case 'high-mgdl':
      return en('glucose.valueLabel', {
        value: '210',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.high'),
      });
    case 'urgent-high-mgdl':
      return en('glucose.valueLabel', {
        value: '295',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.urgentHigh'),
      });
    case 'urgent-low-mmol':
      return en('glucose.valueLabel', {
        value: '2.7',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.urgentLow'),
      });
    case 'low-mmol':
      return en('glucose.valueLabel', {
        value: '3.8',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.low'),
      });
    case 'in-range-mmol':
      return en('glucose.valueLabel', {
        value: '6.2',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.inRange'),
      });
    case 'high-mmol':
      return en('glucose.valueLabel', {
        value: '11.7',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.high'),
      });
    case 'urgent-high-mmol':
      return en('glucose.valueLabel', {
        value: '16.4',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.urgentHigh'),
      });
    case 'stale':
      return en('glucose.valueLabelStale', {
        value: '112',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.inRange'),
      });
    case 'no-reading':
      return en('glucose.noReadingLabel');
    case 'below-range':
      return en('glucose.belowRangeLabel');
    case 'above-range':
      return en('glucose.aboveRangeLabel');
    case 'sensor-error':
      return en('glucose.sensorErrorCode.12');
    case 'size-lg':
      return en('glucose.valueLabel', {
        value: '6.2',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.inRange'),
      });
    default:
      throw new Error(`Unhandled catalog state: ${stateId}`);
  }
}

describe('GlucoseValue', () => {
  describe('catalog states', () => {
    for (const state of glucoseValueCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());
        const glucoseValue = GlucoseValueObject.find(locator, {
          name: expectedStateName(state.id),
        });
        await glucoseValue.expectAccessible();
        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('updates accessible name when re-rendered with a new value', async () => {
    const firstName = en('glucose.valueLabel', {
      value: '112',
      unit: en('glucose.unit.mgdl'),
      range: en('glucose.range.inRange'),
    });
    const nextName = en('glucose.valueLabel', {
      value: '210',
      unit: en('glucose.unit.mgdl'),
      range: en('glucose.range.high'),
    });
    const screen = await renderWithProviders(<GlucoseValue mgdl={112} unit="mg/dL" />);
    const glucoseValue = GlucoseValueObject.find(screen.locator, { name: firstName });
    await glucoseValue.expectAccessible();

    await screen.rerender(<GlucoseValue mgdl={210} unit="mg/dL" />);
    await glucoseValue.expectName(nextName);
  });

  test('uses generic sensor error label for code 9', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={9} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, { name: en('glucose.sensorError') });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
  });

  test('uses specific sensor error label for code 3', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={3} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.sensorErrorCode.3'),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
  });

  test.each([
    [39, en('glucose.belowRangeLabelStale')],
    [401, en('glucose.aboveRangeLabelStale')],
    [12, en('glucose.sensorErrorLabelStale', { error: en('glucose.sensorErrorCode.12') })],
  ])(
    'includes stale word in accessible name for %s when isStale is true',
    async (mgdl, expectedName) => {
      const { container, locator } = await renderWithProviders(
        <GlucoseValue mgdl={mgdl} unit="mg/dL" isStale />,
      );
      const glucoseValue = GlucoseValueObject.find(locator, { name: expectedName });
      await glucoseValue.expectAccessible();
      await expectNoAxeViolations(container);
    },
  );
});
