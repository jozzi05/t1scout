// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { Form } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { RadioGroup, type RadioGroupProps, type RadioOption } from './RadioGroup';

const ALARM_DEFAULT = 'default';
const ALARM_SOFT = 'soft';

function useAlarmItems(): ReadonlyArray<RadioOption> {
  const { t } = useTranslation();
  return [
    { id: ALARM_DEFAULT, label: t('catalog.sample.radioGroupOptionDefault') },
    { id: ALARM_SOFT, label: t('catalog.sample.radioGroupOptionSoft') },
    { id: 'off', label: t('catalog.sample.radioGroupOptionOff') },
  ];
}

function SampleRadioGroup(props: Omit<RadioGroupProps, 'label' | 'items'>) {
  const { t } = useTranslation();
  const items = useAlarmItems();
  return <RadioGroup {...props} label={t('catalog.sample.radioGroupLabel')} items={items} />;
}

function UnitUnselectedRadioGroup() {
  const { t } = useTranslation();
  const items: ReadonlyArray<RadioOption> = [
    { id: 'mgdl', label: t('common.unit.mgdl') },
    { id: 'mmol', label: t('common.unit.mmol') },
  ];
  return <RadioGroup label={t('catalog.sample.radioGroupUnitLabel')} items={items} />;
}

function WithDescriptionRadioGroup() {
  const { t } = useTranslation();
  const items = useAlarmItems();
  return (
    <RadioGroup
      label={t('catalog.sample.radioGroupLabel')}
      description={t('catalog.sample.radioGroupDescription')}
      items={items}
      defaultValue={ALARM_DEFAULT}
    />
  );
}

function OptionDescriptionsRadioGroup() {
  const { t } = useTranslation();
  const items: ReadonlyArray<RadioOption> = [
    {
      id: ALARM_DEFAULT,
      label: t('catalog.sample.radioGroupOptionDefault'),
      description: t('catalog.sample.radioGroupOptionDefaultDescription'),
    },
    {
      id: ALARM_SOFT,
      label: t('catalog.sample.radioGroupOptionSoft'),
      description: t('catalog.sample.radioGroupOptionSoftDescription'),
    },
    {
      id: 'off',
      label: t('catalog.sample.radioGroupOptionOff'),
      description: t('catalog.sample.radioGroupOptionOffDescription'),
    },
  ];
  return (
    <RadioGroup
      label={t('catalog.sample.radioGroupLabel')}
      items={items}
      defaultValue={ALARM_DEFAULT}
    />
  );
}

function DisabledOptionRadioGroup() {
  const { t } = useTranslation();
  const items: ReadonlyArray<RadioOption> = [
    { id: ALARM_DEFAULT, label: t('catalog.sample.radioGroupOptionDefault') },
    { id: ALARM_SOFT, label: t('catalog.sample.radioGroupOptionSoft'), isDisabled: true },
    { id: 'off', label: t('catalog.sample.radioGroupOptionOff') },
  ];
  return (
    <RadioGroup
      label={t('catalog.sample.radioGroupLabel')}
      items={items}
      defaultValue={ALARM_DEFAULT}
    />
  );
}

function RequiredInvalidRadioGroup() {
  const { t } = useTranslation();
  const items = useAlarmItems();
  return (
    <RadioGroup
      label={t('catalog.sample.radioGroupLabel')}
      items={items}
      isRequired
      isInvalid
      errorMessage={t('field.error.requiredRadio')}
    />
  );
}

function ServerErrorRadioGroup() {
  const { t } = useTranslation();
  const items = useAlarmItems();
  const fieldName = 'alarmSound';
  return (
    <Form validationErrors={{ [fieldName]: t('catalog.sample.radioGroupServerError') }}>
      <RadioGroup
        name={fieldName}
        label={t('catalog.sample.radioGroupLabel')}
        items={items}
        defaultValue={ALARM_DEFAULT}
      />
    </Form>
  );
}

export default {
  name: 'RadioGroup',
  states: [
    { id: 'unselected', render: () => <UnitUnselectedRadioGroup /> },
    { id: 'selected', render: () => <SampleRadioGroup defaultValue={ALARM_SOFT} /> },
    { id: 'with-description', render: () => <WithDescriptionRadioGroup /> },
    { id: 'option-descriptions', render: () => <OptionDescriptionsRadioGroup /> },
    {
      id: 'horizontal',
      render: () => <SampleRadioGroup orientation="horizontal" defaultValue={ALARM_DEFAULT} />,
    },
    { id: 'disabled', render: () => <SampleRadioGroup defaultValue={ALARM_DEFAULT} isDisabled /> },
    { id: 'disabled-option', render: () => <DisabledOptionRadioGroup /> },
    { id: 'required-invalid', render: () => <RequiredInvalidRadioGroup /> },
    { id: 'server-error', render: () => <ServerErrorRadioGroup /> },
  ],
} satisfies CatalogEntry;
