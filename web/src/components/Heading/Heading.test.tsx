import { describe, expect, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Heading } from './Heading';
import { HeadingObject } from './Heading.po';

describe('Heading', () => {
  test('levels: renders h1-h6 outline with matching heading levels and names', async () => {
    const { container, locator } = await renderWithProviders(
      <main>
        <Heading level={1} data-testid="heading-level-1">
          {en('app.name')}
        </Heading>
        <Heading level={2} data-testid="heading-level-2">
          {en('catalog.sample.cardHeading')}
        </Heading>
        <Heading level={3} data-testid="heading-level-3">
          {en('catalog.sample.cardHistoryHeading')}
        </Heading>
        <Heading level={4} data-testid="heading-level-4">
          {en('catalog.sample.disclosureTitle')}
        </Heading>
        <Heading level={5} data-testid="heading-level-5">
          {en('catalog.sample.dialogTitle')}
        </Heading>
        <Heading level={6} data-testid="heading-level-6">
          {en('catalog.sample.tableTitle')}
        </Heading>
      </main>,
    );

    await HeadingObject.find(locator, {
      testId: 'heading-level-1',
      name: en('app.name'),
      level: 1,
    }).expectAccessible();
    await HeadingObject.find(locator, {
      testId: 'heading-level-2',
      name: en('catalog.sample.cardHeading'),
      level: 2,
    }).expectAccessible();
    await HeadingObject.find(locator, {
      testId: 'heading-level-3',
      name: en('catalog.sample.cardHistoryHeading'),
      level: 3,
    }).expectAccessible();
    await HeadingObject.find(locator, {
      testId: 'heading-level-4',
      name: en('catalog.sample.disclosureTitle'),
      level: 4,
    }).expectAccessible();
    await HeadingObject.find(locator, {
      testId: 'heading-level-5',
      name: en('catalog.sample.dialogTitle'),
      level: 5,
    }).expectAccessible();
    await HeadingObject.find(locator, {
      testId: 'heading-level-6',
      name: en('catalog.sample.tableTitle'),
      level: 6,
    }).expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('size-independent-of-level: keeps semantic level 2 when size is label', async () => {
    const { container, locator } = await renderWithProviders(
      <main>
        <Heading level={1} data-testid="page-heading">
          {en('catalog.title')}
        </Heading>
        <Heading level={2} size="label" data-testid="heading-size-label">
          {en('catalog.sample.formLabel')}
        </Heading>
      </main>,
    );

    await HeadingObject.find(locator, {
      testId: 'heading-size-label',
      name: en('catalog.sample.formLabel'),
      level: 2,
    }).expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('id names a region via aria-labelledby', async () => {
    const { container, locator } = await renderWithProviders(
      <main>
        <Heading level={1} data-testid="page-heading">
          {en('catalog.title')}
        </Heading>
        <section data-testid="labelled-region" aria-labelledby="section-heading-id">
          <Heading level={2} id="section-heading-id" data-testid="section-heading">
            {en('catalog.sample.cardHeading')}
          </Heading>
        </section>
      </main>,
    );

    await HeadingObject.find(locator, {
      testId: 'section-heading',
      name: en('catalog.sample.cardHeading'),
      level: 2,
    }).expectAccessible();

    const region = locator.getByTestId('labelled-region');
    await expect.element(region).toHaveRole('region');
    await expect.element(region).toHaveAccessibleName(en('catalog.sample.cardHeading'));

    await expectNoAxeViolations(container);
    await screenshot();
  });
});
