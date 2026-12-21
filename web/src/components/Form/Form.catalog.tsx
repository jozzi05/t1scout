// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { TextField } from '../TextField/TextField';
import { Form } from './Form';

function SampleForm({ isPending = false }: { isPending?: boolean }) {
  const { t } = useTranslation();

  return (
    <Form
      aria-label={t(isPending ? 'catalog.sample.formPendingLabel' : 'catalog.sample.formLabel')}
      isPending={isPending}
      onSubmit={() => {}}
    >
      <TextField label={t('catalog.sample.textFieldLabel')} />
      <Button type="submit" isPending={isPending}>
        {t('catalog.sample.save')}
      </Button>
    </Form>
  );
}

export default {
  name: 'Form',
  states: [
    { id: 'default', render: () => <SampleForm /> },
    { id: 'pending', render: () => <SampleForm isPending /> },
  ],
} satisfies CatalogEntry;
