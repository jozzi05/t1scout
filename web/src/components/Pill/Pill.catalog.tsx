// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useLocale } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Icon } from '../Icon/Icon';
import { Pill, type PillProps } from './Pill';

function IobPill(props: Omit<PillProps, 'children' | 'label'>) {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const value = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(1.2);
  return (
    <Pill {...props} label={t('catalog.sample.pillLabel')}>
      {t('field.valueWithUnit', {
        value,
        unit: t('common.unit.insulin'),
      })}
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
  const { locale } = useLocale();
  const value = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(1.2);
  return (
    <Pill>
      {t('field.valueWithUnit', {
        value,
        unit: t('common.unit.insulin'),
      })}
    </Pill>
  );
}

function LongLabelPill() {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const value = new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(1.2);
  return (
    <Pill tone="warning" label={t('catalog.sample.pillLongLabel')}>
      {t('field.valueWithUnit', {
        value,
        unit: t('common.unit.insulin'),
      })}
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
    { id: 'with-icon', render: () => <IobPill icon={<Icon name="circle" />} /> },
    {
      id: 'with-icon-and-tone',
      render: () => <PumpPill tone="warning" icon={<Icon name="circle" />} />,
    },
    { id: 'long-label', render: () => <LongLabelPill /> },
  ],
} satisfies CatalogEntry;
