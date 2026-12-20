import { useTranslation } from 'react-i18next';
import { describe, expect, test } from 'vitest';

import { expectNoAxeViolations } from '../test/axe';
import { en, renderWithProviders, screenshot } from '../test/render';
import { CatalogPage } from './CatalogPage';
import { CatalogPageObject } from './CatalogPage.po';
import type { CatalogEntry } from './entry';

function FixtureTagline() {
  const { t } = useTranslation();
  return <p data-testid="fixture-tagline">{t('app.tagline')}</p>;
}

const unsortedFixtures: CatalogEntry[] = [
  {
    name: 'TimeInRange',
    states: [
      { id: 'default', render: () => <FixtureTagline /> },
      { id: 'no-data', render: () => <FixtureTagline /> },
    ],
  },
  {
    name: 'Button',
    states: [
      { id: 'default', render: () => <FixtureTagline /> },
      { id: 'disabled', render: () => <FixtureTagline /> },
    ],
  },
];

describe('CatalogPage', () => {
  test('renders entries sorted by name with labelled entry and state regions', async () => {
    await renderWithProviders(<CatalogPage entries={unsortedFixtures} />);

    const catalog = CatalogPageObject.find();
    await catalog.expectAccessible();
    await expect.element(catalog.empty()).not.toBeInTheDocument();

    const buttonEntry = catalog.entry('Button');
    const timeInRangeEntry = catalog.entry('TimeInRange');
    await expect.element(buttonEntry).toHaveRole('region');
    await expect.element(buttonEntry).toHaveAccessibleName('Button');
    await expect.element(timeInRangeEntry).toHaveRole('region');
    await expect.element(timeInRangeEntry).toHaveAccessibleName('TimeInRange');

    const buttonEl = await buttonEntry.findElement();
    const timeInRangeEl = await timeInRangeEntry.findElement();
    expect(buttonEl.compareDocumentPosition(timeInRangeEl)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);

    for (const entry of unsortedFixtures) {
      const entryHeading = catalog.entryHeading(entry.name);
      await expect.element(entryHeading).toHaveRole('heading');
      await expect.element(entryHeading).toHaveAccessibleName(entry.name);
      for (const state of entry.states) {
        const stateHeading = catalog.stateHeading(entry.name, state.id);
        await expect.element(stateHeading).toHaveRole('heading');
        await expect.element(stateHeading).toHaveAccessibleName(state.id);
        const stateSection = catalog.state(entry.name, state.id);
        await expect.element(stateSection).toHaveRole('region');
        await expect.element(stateSection).toHaveAccessibleName(`${entry.name} ${state.id}`);
        await expect
          .element(stateSection.getByTestId('fixture-tagline'))
          .toHaveTextContent(en('app.tagline'));
      }
    }

    await expectNoAxeViolations();
    await screenshot();
  });

  test('renders the empty state when there are no entries', async () => {
    await renderWithProviders(<CatalogPage entries={[]} />);

    const catalog = CatalogPageObject.find();
    await catalog.expectAccessible();
    await expect.element(catalog.empty()).toHaveRole('paragraph');
    await expect.element(catalog.empty()).toHaveTextContent(en('catalog.empty'));

    await expectNoAxeViolations();
    await screenshot();
  });

  test('renders default discovered entries accessibly', async () => {
    await renderWithProviders(<CatalogPage />);

    const catalog = CatalogPageObject.find();
    await catalog.expectAccessible();
    await expectNoAxeViolations();
  });
});
