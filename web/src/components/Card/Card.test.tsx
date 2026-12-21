import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Card } from './Card';
import cardCatalog from './Card.catalog';
import { CardObject } from './Card.po';

const headingName = en('catalog.sample.cardHeading');
const bodyText = en('catalog.sample.cardBody');
const saveName = en('catalog.sample.save');

describe('Card', () => {
  describe('catalog states', () => {
    for (const state of cardCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());

        const headingLevel =
          state.id === 'heading-level-2' ? 2 : state.id === 'heading-level-3' ? 3 : 4;
        const hasHeading = state.id !== 'actions-without-heading' && state.id !== 'without-heading';
        const card = CardObject.find(locator, {
          ...(hasHeading ? { heading: headingName, headingLevel } : {}),
          landmark: state.id === 'landmark',
        });
        await card.expectAccessible();
        await card.expectBody(bodyText);

        if (state.id === 'with-actions' || state.id === 'actions-without-heading') {
          const save = ButtonObject.find(card.actions(), { name: saveName });
          await save.expectAccessible();
        }

        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('renders heading levels 2, 3 and 4 with the given name', async () => {
    for (const level of [2, 3, 4] as const) {
      const { container, locator } = await renderWithProviders(
        <Card heading={headingName} headingLevel={level}>
          {bodyText}
        </Card>,
      );

      const card = CardObject.find(locator, { heading: headingName, headingLevel: level });
      await card.expectAccessible();
      await card.expectHeading(level, headingName);
      await expectNoAxeViolations(container);
      await screenshot();
    }
  });

  test('exposes a region named by the heading when landmark is set', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} landmark>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, landmark: true });
    await card.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('is not a region when landmark is off or there is no heading', async () => {
    const withHeading = await renderWithProviders(<Card heading={headingName}>{bodyText}</Card>);
    const headed = CardObject.find(withHeading.locator, { heading: headingName });
    await headed.expectAccessible();
    await expectNoAxeViolations(withHeading.container);

    const withoutHeading = await renderWithProviders(<Card>{bodyText}</Card>);
    const plain = CardObject.find(withoutHeading.locator);
    await plain.expectAccessible();
    await plain.expectBody(bodyText);
    await expectNoAxeViolations(withoutHeading.container);
    await screenshot();
  });

  test('renders actions with a heading and without a heading', async () => {
    const withHeading = await renderWithProviders(
      <Card heading={headingName} actions={<Button>{saveName}</Button>}>
        {bodyText}
      </Card>,
    );
    const headed = CardObject.find(withHeading.locator, { heading: headingName });
    await headed.expectAccessible();
    const headedSave = ButtonObject.find(headed.actions(), { name: saveName });
    await headedSave.expectAccessible();
    await expectNoAxeViolations(withHeading.container);

    const withoutHeading = await renderWithProviders(
      <Card actions={<Button>{saveName}</Button>}>{bodyText}</Card>,
    );
    const plain = CardObject.find(withoutHeading.locator);
    await plain.expectAccessible();
    const plainSave = ButtonObject.find(plain.actions(), { name: saveName });
    await plainSave.expectAccessible();
    await expectNoAxeViolations(withoutHeading.container);
    await screenshot();
  });

  test('finds two cards by their test ids', async () => {
    const { container, locator } = await renderWithProviders(
      <div>
        <Card data-testid="reading-card" heading={headingName}>
          {bodyText}
        </Card>
        <Card data-testid="history-card" heading={en('catalog.sample.cardHistoryHeading')}>
          {en('catalog.sample.cardHistoryBody')}
        </Card>
      </div>,
    );

    const reading = CardObject.find(locator, { testId: 'reading-card', heading: headingName });
    const history = CardObject.find(locator, {
      testId: 'history-card',
      heading: en('catalog.sample.cardHistoryHeading'),
    });
    await reading.expectAccessible();
    await reading.expectBody(bodyText);
    await history.expectAccessible();
    await history.expectBody(en('catalog.sample.cardHistoryBody'));
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
