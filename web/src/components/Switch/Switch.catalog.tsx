// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Switch, type SwitchProps } from './Switch';

function SampleSwitch(props: Omit<SwitchProps, 'label'>) {
  const { t } = useTranslation();
  return <Switch {...props} label={t('catalog.sample.switchLabel')} />;
}

function WithDescriptionSwitch() {
  const { t } = useTranslation();
  return (
    <Switch
      label={t('catalog.sample.switchLabel')}
      description={t('catalog.sample.switchDescription')}
    />
  );
}

function LongLabelSwitch() {
  const { t } = useTranslation();
  return <Switch label={t('catalog.sample.switchLongLabel')} />;
}

export default {
  name: 'Switch',
  states: [
    { id: 'off', render: () => <SampleSwitch /> },
    { id: 'on', render: () => <SampleSwitch defaultSelected /> },
    { id: 'disabled', render: () => <SampleSwitch isDisabled /> },
    { id: 'on-disabled', render: () => <SampleSwitch isDisabled defaultSelected /> },
    { id: 'with-description', render: () => <WithDescriptionSwitch /> },
    { id: 'long-label', render: () => <LongLabelSwitch /> },
  ],
} satisfies CatalogEntry;
