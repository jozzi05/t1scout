import { useTranslation } from 'react-i18next';
import { describe, test } from 'vitest';

import { Text } from '../components/Text/Text';
import { expectNoAxeViolations } from '../test/axe';
import { en, renderWithProviders, screenshot } from '../test/render';
import { CatalogPage } from './CatalogPage';
import { CatalogPageObject } from './CatalogPage.po';
import type { CatalogEntry } from './entry';

function FixtureTagline() {
  const { t } = useTranslation();
  return <Text>{t('app.tagline')}</Text>;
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
    const { locator } = await renderWithProviders(<CatalogPage entries={unsortedFixtures} />);

    const catalog = CatalogPageObject.find(locator);
    await catalog.expectAccessible();
    await catalog.expectNoEmptyState();
    await catalog.expectEntryOrder(['Button', 'TimeInRange']);

    for (const entry of unsortedFixtures) {
      await catalog.expectEntry(entry.name);
      for (const state of entry.states) {
        await catalog.expectState(entry.name, state.id);
        await catalog.expectStateHasText(entry.name, state.id, en('app.tagline'));
      }
    }

    await expectNoAxeViolations();
    await screenshot();
  });

  test('renders the empty state when there are no entries', async () => {
    await renderWithProviders(<CatalogPage entries={[]} />);

    const catalog = CatalogPageObject.find();
    await catalog.expectAccessible();
    await catalog.expectEmptyState();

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
