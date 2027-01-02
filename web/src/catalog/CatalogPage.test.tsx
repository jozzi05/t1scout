import { useTranslation } from 'react-i18next';
import { describe, test } from 'vitest';

import { Text } from '../components/Text/Text';
import { expectNoAxeViolations } from '../test/axe';
import { en, renderWithProviders, screenshot } from '../test/render';
import { CatalogPage } from './CatalogPage';
import {
  CatalogPageObject,
  expectAddressTheme,
  expectDocumentTheme,
  startCatalogAt,
} from './CatalogPage.po';
import type { CatalogEntry } from './entry';

function FixtureTagline() {
  const { t } = useTranslation();
  return <Text>{t('app.tagline')}</Text>;
}

function FixtureLandmarkState() {
  const { t } = useTranslation();
  return (
    <main>
      <Text>{t('app.name')}</Text>
    </main>
  );
}

const fullPageFixtures: CatalogEntry[] = [
  {
    name: 'AppShell',
    states: [
      { id: 'inline', render: () => <FixtureTagline /> },
      { id: 'with-nav', fullPage: true, render: () => <FixtureLandmarkState /> },
    ],
  },
];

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

  test('full-page state shows the preview link and does not render the component', async () => {
    const { locator } = await renderWithProviders(<CatalogPage entries={fullPageFixtures} />);

    const catalog = CatalogPageObject.find(locator);
    await catalog.expectAccessible();
    await catalog.expectNoEmptyState();
    await catalog.expectEntry('AppShell');
    await catalog.expectState('AppShell', 'inline');
    await catalog.expectStateHasText('AppShell', 'inline', en('app.tagline'));
    await catalog.expectState('AppShell', 'with-nav');
    await catalog.expectStateHasText('AppShell', 'with-nav', en('catalog.openFullPagePreview'));
    await catalog.fullPagePreviewLink('AppShell', 'with-nav').expectAccessible();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('design direction: the switcher starts on the default and sets nothing', async () => {
    startCatalogAt('?');
    const { locator } = await renderWithProviders(<CatalogPage entries={fullPageFixtures} />);

    const catalog = CatalogPageObject.find(locator);
    await catalog.expectThemeSwitcher('calm');
    await catalog.fullPagePreviewLink('AppShell', 'with-nav').expectAccessible();
    expectDocumentTheme(undefined);
    expectAddressTheme(undefined);

    await expectNoAxeViolations();
  });

  test('design direction: choosing Signal restyles the document and the links carry it', async () => {
    startCatalogAt('?');
    const { locator } = await renderWithProviders(<CatalogPage entries={fullPageFixtures} />);

    const catalog = CatalogPageObject.find(locator);
    await catalog.themeSwitcher().choose('signal');
    await catalog.expectThemeSwitcher('signal');
    await catalog.fullPagePreviewLink('AppShell', 'with-nav', 'signal').expectAccessible();
    expectDocumentTheme('signal');
    expectAddressTheme('signal');

    await expectNoAxeViolations();
    await screenshot();
  });

  test('design direction: choosing Calm again removes the direction from the document and links', async () => {
    startCatalogAt('?theme=signal');
    const { locator } = await renderWithProviders(<CatalogPage entries={fullPageFixtures} />);

    const catalog = CatalogPageObject.find(locator);
    await catalog.themeSwitcher().choose('calm');
    await catalog.expectThemeSwitcher('calm');
    await catalog.fullPagePreviewLink('AppShell', 'with-nav').expectAccessible();
    expectDocumentTheme(undefined);
    expectAddressTheme(undefined);
  });

  test('design direction: an address with ?theme=warm opens the catalog in Warm', async () => {
    startCatalogAt('?theme=warm');
    const { locator } = await renderWithProviders(<CatalogPage entries={fullPageFixtures} />);

    const catalog = CatalogPageObject.find(locator);
    await catalog.expectThemeSwitcher('warm');
    await catalog.fullPagePreviewLink('AppShell', 'with-nav', 'warm').expectAccessible();
    expectDocumentTheme('warm');

    await expectNoAxeViolations();
  });

  test('renders default discovered entries accessibly', async () => {
    await renderWithProviders(<CatalogPage />);

    const catalog = CatalogPageObject.find();
    await catalog.expectAccessible();
    await expectNoAxeViolations();
  });
});
