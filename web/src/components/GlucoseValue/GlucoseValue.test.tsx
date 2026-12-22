import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { GlucoseValue } from './GlucoseValue';
import { GlucoseValueObject } from './GlucoseValue.po';

describe('GlucoseValue', () => {
  test('urgent-low-mgdl: renders urgent low mg/dL reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={48} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '48',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.urgentLow'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('low-mgdl: renders low mg/dL reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={68} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '68',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.low'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('in-range-mgdl: renders in-range mg/dL reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={112} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '112',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('high-mgdl: renders high mg/dL reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={210} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '210',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.high'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('urgent-high-mgdl: renders urgent high mg/dL reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={295} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '295',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.urgentHigh'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('urgent-low-mmol: renders urgent low mmol/L reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={48} unit="mmol/L" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '2.7',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.urgentLow'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('low-mmol: renders low mmol/L reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={68} unit="mmol/L" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '3.8',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.low'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('in-range-mmol: renders in-range mmol/L reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={112} unit="mmol/L" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '6.2',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('high-mmol: renders high mmol/L reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={210} unit="mmol/L" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '11.7',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.high'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('urgent-high-mmol: renders urgent high mmol/L reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={295} unit="mmol/L" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '16.4',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.urgentHigh'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('stale: renders stale reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={112} unit="mg/dL" isStale />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabelStale', {
        value: '112',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.inRange'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('no-reading: renders no-reading state accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={null} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.noReadingLabel'),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('below-range: renders below-range reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={39} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.belowRangeLabel'),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('above-range: renders above-range reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={401} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.aboveRangeLabel'),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('sensor-error: renders sensor error reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={12} unit="mg/dL" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.sensorErrorCode.12'),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('meter-low: renders meter reading below 40 mg/dL as value and urgent low without sensor error text', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={30} unit="mg/dL" source="meter" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '30',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.urgentLow'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('meter-high: renders meter reading above 400 mg/dL as value and urgent high', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={450} unit="mg/dL" source="meter" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '450',
        unit: en('glucose.unit.mgdl'),
        range: en('glucose.range.urgentHigh'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
  });

  test('meter-low-mmol: renders meter reading below 40 mg/dL in mmol/L', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={30} unit="mmol/L" source="meter" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '1.7',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.urgentLow'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
  });

  test('size-lg: renders large mmol/L reading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <GlucoseValue mgdl={112} unit="mmol/L" size="lg" />,
    );
    const glucoseValue = GlucoseValueObject.find(locator, {
      name: en('glucose.valueLabel', {
        value: '6.2',
        unit: en('glucose.unit.mmol'),
        range: en('glucose.range.inRange'),
      }),
    });
    await glucoseValue.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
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
