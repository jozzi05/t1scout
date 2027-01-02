import { useTranslation } from 'react-i18next';

import { Heading } from '../components/Heading/Heading';
import { Link } from '../components/Link/Link';
import { Text } from '../components/Text/Text';
import { entries as discoveredEntries } from './entries';
import { toKebabCase, type CatalogEntry } from './entry';
import { CATALOG_PATH } from './route';
import { useCatalogTheme } from './theme';

export interface CatalogStatePreviewProps {
  entrySlug: string;
  stateId: string;
  /** Override discovered catalog entries (used by tests). */
  entries?: readonly CatalogEntry[];
}

/**
 * Dev-only page mounted at `/dev/components/<entry>/<state>` that renders a single full-page
 * catalog state without wrapping it in a catalog `<main>` landmark.
 * Resolves only states marked `fullPage: true`; every other slug pair renders the not-found page.
 */
export function CatalogStatePreview({
  entrySlug,
  stateId,
  entries = discoveredEntries,
}: CatalogStatePreviewProps) {
  const { t } = useTranslation();
  // Applies the design direction named in the address (`?theme=`) to the document.
  useCatalogTheme();
  const entry = entries.find((candidate) => toKebabCase(candidate.name) === entrySlug);
  const state = entry?.states.find((candidate) => candidate.id === stateId);

  if (state?.fullPage === true) {
    return <div data-testid="catalog-state-preview">{state.render()}</div>;
  }

  return (
    <main
      data-testid="catalog-state-preview-not-found"
      className="mx-auto flex min-h-dvh max-w-5xl flex-col gap-4 bg-surface p-6 font-body text-on-surface"
    >
      <Heading level={1} data-testid="catalog-state-preview-not-found-title">
        {t('catalog.previewNotFoundTitle')}
      </Heading>
      <Text variant="muted" data-testid="catalog-state-preview-not-found-message">
        {t('catalog.previewNotFound')}
      </Text>
      <Link href={CATALOG_PATH} data-testid="catalog-state-preview-back-link">
        {t('catalog.backToCatalog')}
      </Link>
    </main>
  );
}

export default CatalogStatePreview;
