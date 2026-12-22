import { useTranslation } from 'react-i18next';

import { HOME_LINK } from '../app/links';
import { EmptyState } from '../components/EmptyState/EmptyState';
import { Heading } from '../components/Heading/Heading';
import { Link } from '../components/Link/Link';

/** Rendered inside `AppShell` when no client route matches the current URL. */
export function NotFoundPage() {
  const { t } = useTranslation();

  return (
    <>
      <Heading level={1} data-testid="not-found-heading">
        {t('notFound.title')}
      </Heading>
      <EmptyState
        data-testid="not-found-state"
        title={t('notFound.stateTitle')}
        action={
          <Link href={HOME_LINK.to} data-testid="not-found-home-link">
            {t('notFound.backHome')}
          </Link>
        }
      >
        {t('notFound.body')}
      </EmptyState>
    </>
  );
}
