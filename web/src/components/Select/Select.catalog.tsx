// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { Form } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Select, type SelectItem, type SelectProps } from './Select';

const RANGE_6H = '6h';
const RANGE_LONG = 'long';

function useRangeItems(): ReadonlyArray<SelectItem> {
  const { t } = useTranslation();
  return [
    { id: '1h', label: t('catalog.sample.selectRangeHours', { count: 1 }) },
    { id: '3h', label: t('catalog.sample.selectRangeHours', { count: 3 }) },
    { id: RANGE_6H, label: t('catalog.sample.selectRangeHours', { count: 6 }) },
    { id: '12h', label: t('catalog.sample.selectRangeHours', { count: 12 }) },
    { id: '24h', label: t('catalog.sample.selectRangeHours', { count: 24 }) },
  ];
}

function SampleSelect(props: Omit<SelectProps, 'label' | 'items'>) {
  const { t } = useTranslation();
  const items = useRangeItems();
  return <Select {...props} label={t('catalog.sample.selectLabel')} items={items} />;
}

function WithDescriptionSelect() {
  const { t } = useTranslation();
  const items = useRangeItems();
  return (
    <Select
      label={t('catalog.sample.selectLabel')}
      description={t('catalog.sample.selectDescription')}
      items={items}
      defaultValue={RANGE_6H}
    />
  );
}

function DisabledOptionSelect() {
  const { t } = useTranslation();
  const items: ReadonlyArray<SelectItem> = [
    { id: '1h', label: t('catalog.sample.selectRangeHours', { count: 1 }) },
    { id: '3h', label: t('catalog.sample.selectRangeHours', { count: 3 }), isDisabled: true },
    { id: RANGE_6H, label: t('catalog.sample.selectRangeHours', { count: 6 }) },
    { id: '12h', label: t('catalog.sample.selectRangeHours', { count: 12 }) },
    { id: '24h', label: t('catalog.sample.selectRangeHours', { count: 24 }) },
  ];
  return <Select label={t('catalog.sample.selectLabel')} items={items} defaultValue={RANGE_6H} />;
}

function RequiredInvalidSelect() {
  const { t } = useTranslation();
  const items = useRangeItems();
  return (
    <Select
      label={t('catalog.sample.selectLabel')}
      items={items}
      isRequired
      isInvalid
      errorMessage={t('field.error.requiredSelect')}
    />
  );
}

function ServerErrorSelect() {
  const { t } = useTranslation();
  const items = useRangeItems();
  const fieldName = 'chartRange';
  return (
    <Form validationErrors={{ [fieldName]: t('catalog.sample.selectServerError') }}>
      <Select
        name={fieldName}
        label={t('catalog.sample.selectLabel')}
        items={items}
        defaultValue={RANGE_6H}
      />
    </Form>
  );
}

function LongOptionSelect() {
  const { t } = useTranslation();
  const items: ReadonlyArray<SelectItem> = [
    { id: '1h', label: t('catalog.sample.selectRangeHours', { count: 1 }) },
    { id: '3h', label: t('catalog.sample.selectRangeHours', { count: 3 }) },
    { id: RANGE_6H, label: t('catalog.sample.selectRangeHours', { count: 6 }) },
    { id: '12h', label: t('catalog.sample.selectRangeHours', { count: 12 }) },
    { id: RANGE_LONG, label: t('catalog.sample.selectLongOption') },
  ];
  return <Select label={t('catalog.sample.selectLabel')} items={items} defaultValue={RANGE_LONG} />;
}

export default {
  name: 'Select',
  states: [
    { id: 'placeholder', render: () => <SampleSelect /> },
    { id: 'selected', render: () => <SampleSelect defaultValue={RANGE_6H} /> },
    { id: 'with-description', render: () => <WithDescriptionSelect /> },
    { id: 'disabled', render: () => <SampleSelect defaultValue={RANGE_6H} isDisabled /> },
    { id: 'disabled-option', render: () => <DisabledOptionSelect /> },
    { id: 'required-invalid', render: () => <RequiredInvalidSelect /> },
    { id: 'server-error', render: () => <ServerErrorSelect /> },
    { id: 'long-option', render: () => <LongOptionSelect /> },
  ],
} satisfies CatalogEntry;
