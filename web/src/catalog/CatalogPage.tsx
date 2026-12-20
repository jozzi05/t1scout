import { useTranslation } from 'react-i18next';

import { entries as discoveredEntries } from './entries';
import { toKebabCase, type CatalogEntry } from './entry';

export interface CatalogPageProps {
  /** Override discovered catalog entries (used by tests). */
  entries?: readonly CatalogEntry[];
}

/**
 * Dev-only page mounted at `/dev/components` that renders every catalog component in every state.
 * Excluded from production builds because `main.tsx` only imports it behind `import.meta.env.DEV`.
 */
export function CatalogPage({ entries = discoveredEntries }: CatalogPageProps) {
  const { t } = useTranslation();
  const sortedEntries = [...entries].sort((a, b) => a.name.localeCompare(b.name, 'en'));

  return (
    <main
      data-testid="catalog-page"
      className="mx-auto flex min-h-dvh max-w-5xl flex-col gap-8 bg-surface p-6 font-body text-on-surface"
    >
      <h1 data-testid="catalog-heading" className="font-heading text-3xl font-semibold">
        {t('catalog.title')}
      </h1>

      {sortedEntries.length === 0 ? (
        <p data-testid="catalog-empty" className="text-base text-muted">
          {t('catalog.empty')}
        </p>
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
                <h2
                  id={entryHeadingId}
                  data-testid={entryHeadingId}
                  className="font-heading text-2xl font-semibold"
                >
                  {entry.name}
                </h2>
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
                        <h3
                          id={stateHeadingId}
                          data-testid={stateHeadingId}
                          className="font-mono text-sm font-medium text-muted"
                        >
                          {state.id}
                        </h3>
                        <div data-testid={`catalog-state-content-${entrySlug}-${state.id}`}>
                          {state.render()}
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
