// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Pill, type PillProps } from './Pill';

function SampleIcon() {
  return (
    <svg className="size-4" viewBox="0 0 16 16" aria-hidden="true" fill="currentColor">
      <circle cx="8" cy="8" r="3" />
    </svg>
  );
}

function IobPill(props: Omit<PillProps, 'children' | 'label'>) {
  const { t } = useTranslation();
  return (
    <Pill {...props} label={t('catalog.sample.pillLabel')}>
      {t('catalog.sample.pillValue')}
    </Pill>
  );
}

function SensorPill(props: Omit<PillProps, 'children' | 'label'>) {
  const { t } = useTranslation();
  return (
    <Pill {...props} label={t('catalog.sample.pillSensorLabel')}>
      {t('catalog.sample.pillSensorValue')}
    </Pill>
  );
}

function PumpPill(props: Omit<PillProps, 'children' | 'label'>) {
  const { t } = useTranslation();
  return (
    <Pill {...props} label={t('catalog.sample.pillPumpLabel')}>
      {t('catalog.sample.pillPumpValue')}
    </Pill>
  );
}

function ValueOnlyPill() {
  const { t } = useTranslation();
  return <Pill>{t('catalog.sample.pillValue')}</Pill>;
}

function LongLabelPill() {
  const { t } = useTranslation();
  return (
    <Pill tone="warning" label={t('catalog.sample.pillLongLabel')}>
      {t('catalog.sample.pillValue')}
    </Pill>
  );
}

export default {
  name: 'Pill',
  states: [
    { id: 'neutral', render: () => <IobPill /> },
    { id: 'success', render: () => <SensorPill tone="success" /> },
    { id: 'warning', render: () => <PumpPill tone="warning" /> },
    { id: 'danger', render: () => <PumpPill tone="danger" /> },
    { id: 'value-only', render: () => <ValueOnlyPill /> },
    { id: 'with-icon', render: () => <IobPill icon={<SampleIcon />} /> },
    { id: 'with-icon-and-tone', render: () => <PumpPill tone="warning" icon={<SampleIcon />} /> },
    { id: 'long-label', render: () => <LongLabelPill /> },
  ],
} satisfies CatalogEntry;
