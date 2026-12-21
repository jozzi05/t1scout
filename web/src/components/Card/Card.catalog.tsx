// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { Card, type CardProps } from './Card';

function CardSample(props: Omit<CardProps, 'children' | 'heading'> & { heading?: boolean }) {
  const { t } = useTranslation();
  // Level 4 sits under the catalog page h1, the entry h2 and the state h3.
  const { heading = true, headingLevel = 4, ...rest } = props;
  return (
    <Card
      {...rest}
      headingLevel={headingLevel}
      {...(heading ? { heading: t('catalog.sample.cardHeading') } : {})}
    >
      {t('catalog.sample.cardBody')}
    </Card>
  );
}

function SaveAction() {
  const { t } = useTranslation();
  return <Button>{t('catalog.sample.save')}</Button>;
}

export default {
  name: 'Card',
  states: [
    { id: 'heading', render: () => <CardSample /> },
    { id: 'heading-level-2', render: () => <CardSample headingLevel={2} /> },
    { id: 'heading-level-3', render: () => <CardSample headingLevel={3} /> },
    { id: 'landmark', render: () => <CardSample landmark /> },
    { id: 'with-actions', render: () => <CardSample actions={<SaveAction />} /> },
    {
      id: 'actions-without-heading',
      render: () => <CardSample heading={false} actions={<SaveAction />} />,
    },
    { id: 'without-heading', render: () => <CardSample heading={false} /> },
  ],
} satisfies CatalogEntry;
