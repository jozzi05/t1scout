// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useLocale } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { NumberField } from './NumberField';

function MgdlNumberField() {
  const { t } = useTranslation();
  return (
    <NumberField
      label={t('catalog.sample.numberFieldMgdlLabel')}
      unit={t('common.unit.mgdl')}
      minValue={0}
      step={1}
      defaultValue={70}
    />
  );
}

function MmolNumberField() {
  const { t } = useTranslation();
  return (
    <NumberField
      label={t('catalog.sample.numberFieldMmolLabel')}
      unit={t('common.unit.mmol')}
      minValue={0}
      step={0.1}
      defaultValue={5.5}
    />
  );
}

function InsulinNumberField() {
  const { t } = useTranslation();
  return (
    <NumberField
      label={t('catalog.sample.numberFieldInsulinLabel')}
      unit={t('common.unit.insulin')}
      minValue={0}
      maxValue={25}
      step={0.05}
      defaultValue={1.5}
    />
  );
}

function CarbsNumberField() {
  const { t } = useTranslation();
  return (
    <NumberField
      label={t('catalog.sample.numberFieldCarbsLabel')}
      unit={t('common.unit.carbs')}
      minValue={0}
      step={1}
      defaultValue={45}
    />
  );
}

function OutOfRangeNumberField() {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const min = new Intl.NumberFormat(locale, {
    useGrouping: false,
  }).format(40);
  // Native validation only reports rangeUnderflow after blur/submit, so the static catalog
  // preview forces isInvalid with the locale-formatted range message.
  return (
    <NumberField
      label={t('catalog.sample.numberFieldMgdlLabel')}
      unit={t('common.unit.mgdl')}
      minValue={40}
      maxValue={400}
      step={1}
      defaultValue={30}
      isInvalid
      errorMessage={t('field.error.rangeUnderflow', {
        min: t('field.valueWithUnit', { value: min, unit: t('common.unit.mgdl') }),
      })}
    />
  );
}

function DisabledNumberField() {
  const { t } = useTranslation();
  return (
    <NumberField
      label={t('catalog.sample.numberFieldMgdlLabel')}
      unit={t('common.unit.mgdl')}
      minValue={0}
      step={1}
      defaultValue={100}
      isDisabled
    />
  );
}

export default {
  name: 'NumberField',
  states: [
    { id: 'mgdl', render: () => <MgdlNumberField /> },
    { id: 'mmol', render: () => <MmolNumberField /> },
    { id: 'insulin', render: () => <InsulinNumberField /> },
    { id: 'carbs', render: () => <CarbsNumberField /> },
    { id: 'out-of-range', render: () => <OutOfRangeNumberField /> },
    { id: 'disabled', render: () => <DisabledNumberField /> },
  ],
} satisfies CatalogEntry;
