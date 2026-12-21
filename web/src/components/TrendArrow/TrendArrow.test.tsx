import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { TrendArrow } from './TrendArrow';
import { TrendArrowObject } from './TrendArrow.po';

describe('TrendArrow', () => {
  test('triple-up: renders TripleUp trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="TripleUp" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.TripleUp'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('double-up: renders DoubleUp trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="DoubleUp" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.DoubleUp'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('single-up: renders SingleUp trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="SingleUp" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.SingleUp'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('forty-five-up: renders FortyFiveUp trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <TrendArrow direction="FortyFiveUp" />,
    );
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.FortyFiveUp'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('flat: renders Flat trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="Flat" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.Flat'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('forty-five-down: renders FortyFiveDown trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <TrendArrow direction="FortyFiveDown" />,
    );
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.FortyFiveDown'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('single-down: renders SingleDown trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="SingleDown" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.SingleDown'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('double-down: renders DoubleDown trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="DoubleDown" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.DoubleDown'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('triple-down: renders TripleDown trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="TripleDown" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.TripleDown'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('not-computable: renders NOT COMPUTABLE trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <TrendArrow direction="NOT COMPUTABLE" />,
    );
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.NOT COMPUTABLE'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('rate-out-of-range: renders RATE OUT OF RANGE trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <TrendArrow direction="RATE OUT OF RANGE" />,
    );
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.RATE OUT OF RANGE'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('none: renders NONE trend arrow accessibly', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="NONE" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.NONE'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('normalises direction alias', async () => {
    const { container, locator } = await renderWithProviders(<TrendArrow direction="SlightUp" />);
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.FortyFiveUp'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
  });

  test('maps unknown direction string to No trend', async () => {
    const { container, locator } = await renderWithProviders(
      <TrendArrow direction="something-unexpected" />,
    );
    const trendArrow = TrendArrowObject.find(locator, {
      name: en('glucose.direction.NONE'),
    });
    await trendArrow.expectAccessible();
    await expectNoAxeViolations(container);
  });
});
