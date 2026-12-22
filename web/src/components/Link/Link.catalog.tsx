// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Link } from './Link';

function InlineLinkSample() {
  const { t } = useTranslation();
  return <Link href="#report">{t('catalog.sample.linkInline')}</Link>;
}

function NavLinksSample() {
  const { t } = useTranslation();
  return (
    <nav aria-label={t('catalog.sample.linkNavLabel')}>
      <ul className="flex flex-col gap-1">
        <li>
          <Link variant="nav" href="#dashboard" isCurrent data-testid="link-dashboard">
            {t('catalog.sample.linkNavDashboard')}
          </Link>
        </li>
        <li>
          <Link variant="nav" href="#reports" data-testid="link-reports">
            {t('catalog.sample.linkNavReports')}
          </Link>
        </li>
        <li>
          <Link variant="nav" href="#settings" data-testid="link-settings">
            {t('catalog.sample.linkNavSettings')}
          </Link>
        </li>
      </ul>
    </nav>
  );
}

export default {
  name: 'Link',
  states: [
    { id: 'inline', render: () => <InlineLinkSample /> },
    { id: 'nav', render: () => <NavLinksSample /> },
  ],
} satisfies CatalogEntry;
