import { useTranslation } from 'react-i18next';
import { describe, expect, test } from 'vitest';

import { Heading } from '../components/Heading/Heading';
import { Text } from '../components/Text/Text';
import { expectNoAxeViolations } from '../test/axe';
import { en, renderWithProviders, screenshot } from '../test/render';
import { CatalogStatePreview } from './CatalogStatePreview';
import { CatalogStatePreviewObject } from './CatalogStatePreview.po';
import { expectDocumentTheme, startCatalogAt } from './CatalogPage.po';
import type { CatalogEntry } from './entry';

function FixtureFullPage() {
  const { t } = useTranslation();
  return (
    <main data-testid="fixture-full-page-main">
      <Heading level={1} data-testid="fixture-full-page-heading">
        {t('app.name')}
      </Heading>
    </main>
  );
}

function FixtureInline() {
  const { t } = useTranslation();
  return <Text>{t('app.tagline')}</Text>;
}

const fixtures: CatalogEntry[] = [
  {
    name: 'AppShell',
    states: [
      { id: 'with-nav', fullPage: true, render: () => <FixtureFullPage /> },
      { id: 'inline', render: () => <FixtureInline /> },
    ],
  },
];

describe('CatalogStatePreview', () => {
  test('renders the single full-page state', async () => {
    const { locator } = await renderWithProviders(
      <CatalogStatePreview entrySlug="app-shell" stateId="with-nav" entries={fixtures} />,
    );

    const preview = CatalogStatePreviewObject.find(locator);
    await preview.expectShowsState(en('app.name'));
    await expect.element(locator.getByTestId('fixture-full-page-main')).toHaveRole('main');
    await expect.element(locator.getByTestId('fixture-full-page-heading')).toHaveRole('heading');
    await expect
      .element(locator.getByTestId('fixture-full-page-heading'))
      .toHaveAccessibleName(en('app.name'));

    await expectNoAxeViolations();
    await screenshot();
  });

  test('unknown entry shows a not-found message', async () => {
    const { locator } = await renderWithProviders(
      <CatalogStatePreview entrySlug="no-such-entry" stateId="default" entries={fixtures} />,
    );

    const preview = CatalogStatePreviewObject.findNotFound(locator);
    await preview.expectNotFound();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('unknown state shows a not-found message', async () => {
    const { locator } = await renderWithProviders(
      <CatalogStatePreview entrySlug="app-shell" stateId="no-such-state" entries={fixtures} />,
    );

    const preview = CatalogStatePreviewObject.findNotFound(locator);
    await preview.expectNotFound();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('inline state shows a not-found message', async () => {
    const { locator } = await renderWithProviders(
      <CatalogStatePreview entrySlug="app-shell" stateId="inline" entries={fixtures} />,
    );

    const preview = CatalogStatePreviewObject.findNotFound(locator);
    await preview.expectNotFound();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('applies the design direction named in the address', async () => {
    startCatalogAt('?theme=warm');
    const { locator } = await renderWithProviders(
      <CatalogStatePreview entrySlug="app-shell" stateId="with-nav" entries={fixtures} />,
    );

    await CatalogStatePreviewObject.find(locator).expectShowsState(en('app.name'));
    expectDocumentTheme('warm');

    await expectNoAxeViolations();
  });

  test('an unknown design direction falls back to the default', async () => {
    startCatalogAt('?theme=neon');
    const { locator } = await renderWithProviders(
      <CatalogStatePreview entrySlug="app-shell" stateId="with-nav" entries={fixtures} />,
    );

    await CatalogStatePreviewObject.find(locator).expectShowsState(en('app.name'));
    expectDocumentTheme(undefined);
  });
});
