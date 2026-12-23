// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button, type ButtonProps } from './Button';

function SaveButtonSample(props: Omit<ButtonProps, 'children'>) {
  const { t } = useTranslation();
  return <Button {...props}>{t('catalog.sample.save')}</Button>;
}

function DeleteButtonSample(props: Omit<ButtonProps, 'children'>) {
  const { t } = useTranslation();
  return <Button {...props}>{t('catalog.sample.delete')}</Button>;
}

export default {
  name: 'Button',
  states: [
    { id: 'primary', render: () => <SaveButtonSample variant="primary" /> },
    { id: 'secondary', render: () => <SaveButtonSample variant="secondary" /> },
    { id: 'quiet', render: () => <SaveButtonSample variant="quiet" /> },
    { id: 'quiet-on-tone', render: () => <SaveButtonSample variant="quiet-on-tone" /> },
    { id: 'danger', render: () => <DeleteButtonSample variant="danger" /> },
    { id: 'disabled', render: () => <SaveButtonSample isDisabled /> },
    { id: 'pending', render: () => <SaveButtonSample isPending /> },
  ],
} satisfies CatalogEntry;
