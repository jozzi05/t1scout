import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Card } from './Card';
import { CardObject } from './Card.po';

const headingName = en('catalog.sample.cardHeading');
const bodyText = en('catalog.sample.cardBody');
const saveName = en('catalog.sample.save');

describe('Card', () => {
  test('heading: renders card with default heading level 4 accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={4}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 4 });
    await card.expectAccessible();
    await card.expectBody(bodyText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('heading-level-2: renders card with heading level 2 accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={2}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 2 });
    await card.expectAccessible();
    await card.expectBody(bodyText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('heading-level-3: renders card with heading level 3 accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={3}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 3 });
    await card.expectAccessible();
    await card.expectBody(bodyText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('landmark: renders landmark card named by its heading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={4} landmark>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, {
      heading: headingName,
      headingLevel: 4,
      landmark: true,
    });
    await card.expectAccessible();
    await card.expectBody(bodyText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-actions: renders card with heading and actions accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={4} actions={<Button>{saveName}</Button>}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 4 });
    await card.expectAccessible();
    await card.expectBody(bodyText);
    const save = ButtonObject.find(card.actions(), { name: saveName });
    await save.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('actions-without-heading: renders card with actions and no heading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card headingLevel={4} actions={<Button>{saveName}</Button>}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator);
    await card.expectAccessible();
    await card.expectBody(bodyText);
    const save = ButtonObject.find(card.actions(), { name: saveName });
    await save.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('without-heading: renders card without heading accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Card headingLevel={4}>{bodyText}</Card>,
    );

    const card = CardObject.find(locator);
    await card.expectAccessible();
    await card.expectBody(bodyText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders heading level 2 with the given name', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={2}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 2 });
    await card.expectAccessible();
    await card.expectHeading(2, headingName);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders heading level 3 with the given name', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={3}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 3 });
    await card.expectAccessible();
    await card.expectHeading(3, headingName);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders heading level 4 with the given name', async () => {
    const { container, locator } = await renderWithProviders(
      <Card heading={headingName} headingLevel={4}>
        {bodyText}
      </Card>,
    );

    const card = CardObject.find(locator, { heading: headingName, headingLevel: 4 });
    await card.expectAccessible();
    await card.expectHeading(4, headingName);
    await expectNoAxeViolations(container);
    await screenshot();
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
