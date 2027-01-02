import { useTranslation } from 'react-i18next';

import { Heading } from '../components/Heading/Heading';
import { Text } from '../components/Text/Text';
import { Link } from '../components/Link/Link';
import { RadioGroup } from '../components/RadioGroup/RadioGroup';
import { entries as discoveredEntries } from './entries';
import { catalogStatePreviewPath, toKebabCase, type CatalogEntry } from './entry';
import { CATALOG_THEMES, useCatalogTheme, withCatalogTheme } from './theme';

export interface CatalogPageProps {
  /** Override discovered catalog entries (used by tests). */
  entries?: readonly CatalogEntry[];
}

/**
 * Dev-only page mounted at `/dev/components` that renders every catalog component in every state, in the
 * design direction chosen at the top (`?theme=`, docs/design/README.md).
 * Excluded from production builds because `main.tsx` only imports it behind `import.meta.env.DEV`.
 */
export function CatalogPage({ entries = discoveredEntries }: CatalogPageProps) {
  const { t } = useTranslation();
  const [theme, setTheme] = useCatalogTheme();
  const themeItems = [
    { id: 'calm', label: t('catalog.theme.calm') },
    { id: 'signal', label: t('catalog.theme.signal') },
    { id: 'warm', label: t('catalog.theme.warm') },
    { id: 'example', label: t('catalog.theme.example') },
    { id: 'round-buttons', label: t('catalog.theme.roundButtons') },
  ];
  const sortedEntries = [...entries].sort((a, b) => a.name.localeCompare(b.name, 'en'));

  return (
    <main
      data-testid="catalog-page"
      className="mx-auto flex min-h-dvh max-w-5xl flex-col gap-8 bg-surface p-6 font-body text-on-surface"
    >
      <Heading level={1} data-testid="catalog-heading">
        {t('catalog.title')}
      </Heading>

      <RadioGroup
        data-testid="catalog-theme"
        label={t('catalog.theme.label')}
        description={t('catalog.theme.description')}
        orientation="horizontal"
        value={theme}
        onChange={(value) => {
          const next = CATALOG_THEMES.find((candidate) => candidate === value);
          if (next !== undefined) setTheme(next);
        }}
        items={themeItems}
      />

      {sortedEntries.length === 0 ? (
        <Text variant="muted" data-testid="catalog-empty">
          {t('catalog.empty')}
        </Text>
      ) : (
        <div className="flex flex-col gap-10">
          {sortedEntries.map((entry) => {
            const entrySlug = toKebabCase(entry.name);
            const entryHeadingId = `catalog-entry-heading-${entrySlug}`;

            return (
              <section
                key={entry.name}
                data-testid={`catalog-entry-${entrySlug}`}
                aria-labelledby={entryHeadingId}
                className="flex flex-col gap-4 border-t border-border pt-6"
              >
                <Heading level={2} id={entryHeadingId} data-testid={entryHeadingId}>
                  {entry.name}
                </Heading>
                <div className="flex flex-col gap-4">
                  {entry.states.map((state) => {
                    const stateHeadingId = `catalog-state-heading-${entrySlug}-${state.id}`;

                    return (
                      <section
                        key={state.id}
                        data-testid={`catalog-state-${entrySlug}-${state.id}`}
                        aria-labelledby={`${entryHeadingId} ${stateHeadingId}`}
                        className="flex flex-col gap-3 rounded-md border border-border bg-surface-raised p-4"
                      >
                        <Heading
                          level={3}
                          size="label"
                          id={stateHeadingId}
                          data-testid={stateHeadingId}
                        >
                          {state.id}
                        </Heading>
                        <div data-testid={`catalog-state-content-${entrySlug}-${state.id}`}>
                          {state.fullPage === true ? (
                            <Link
                              href={withCatalogTheme(
                                catalogStatePreviewPath(entry.name, state.id),
                                theme,
                              )}
                              data-testid={`catalog-open-full-page-${entrySlug}-${state.id}`}
                            >
                              {t('catalog.openFullPagePreview')}
                            </Link>
                          ) : (
                            state.render()
                          )}
                        </div>
                      </section>
                    );
                  })}
                </div>
              </section>
            );
          })}
        </div>
      )}
    </main>
  );
}

export default CatalogPage;
