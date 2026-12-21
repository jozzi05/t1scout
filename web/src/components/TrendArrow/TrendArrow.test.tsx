import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { TrendArrow } from './TrendArrow';
import trendArrowCatalog from './TrendArrow.catalog';
import { TrendArrowObject } from './TrendArrow.po';

function expectedStateName(stateId: string): string {
  switch (stateId) {
    case 'triple-up':
      return en('glucose.direction.TripleUp');
    case 'double-up':
      return en('glucose.direction.DoubleUp');
    case 'single-up':
      return en('glucose.direction.SingleUp');
    case 'forty-five-up':
      return en('glucose.direction.FortyFiveUp');
    case 'flat':
      return en('glucose.direction.Flat');
    case 'forty-five-down':
      return en('glucose.direction.FortyFiveDown');
    case 'single-down':
      return en('glucose.direction.SingleDown');
    case 'double-down':
      return en('glucose.direction.DoubleDown');
    case 'triple-down':
      return en('glucose.direction.TripleDown');
    case 'not-computable':
      return en('glucose.direction.NOT COMPUTABLE');
    case 'rate-out-of-range':
      return en('glucose.direction.RATE OUT OF RANGE');
    case 'none':
      return en('glucose.direction.NONE');
    default:
      throw new Error(`Unhandled catalog state: ${stateId}`);
  }
}

describe('TrendArrow', () => {
  describe('catalog states', () => {
    for (const state of trendArrowCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());
        const trendArrow = TrendArrowObject.find(locator, {
          name: expectedStateName(state.id),
        });
        await trendArrow.expectAccessible();
        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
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
