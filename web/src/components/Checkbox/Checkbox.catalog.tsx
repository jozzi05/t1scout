// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { Form } from 'react-aria-components';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Checkbox, type CheckboxProps } from './Checkbox';

function SampleCheckbox(props: Omit<CheckboxProps, 'label'>) {
  const { t } = useTranslation();
  return <Checkbox {...props} label={t('catalog.sample.checkboxLabel')} />;
}

function WithDescriptionCheckbox() {
  const { t } = useTranslation();
  return (
    <Checkbox
      label={t('catalog.sample.checkboxLabel')}
      description={t('catalog.sample.checkboxDescription')}
    />
  );
}

function LongLabelCheckbox() {
  const { t } = useTranslation();
  return <Checkbox label={t('catalog.sample.checkboxLongLabel')} />;
}

function RequiredInvalidCheckbox() {
  const { t } = useTranslation();
  return (
    <Checkbox
      label={t('catalog.sample.checkboxRequiredLabel')}
      isRequired
      isInvalid
      errorMessage={t('field.error.requiredCheckbox')}
    />
  );
}

function ServerErrorCheckbox() {
  const { t } = useTranslation();
  const fieldName = 'rememberDevice';
  return (
    <Form validationErrors={{ [fieldName]: t('catalog.sample.checkboxServerError') }}>
      <Checkbox name={fieldName} label={t('catalog.sample.checkboxRequiredLabel')} />
    </Form>
  );
}

export default {
  name: 'Checkbox',
  states: [
    { id: 'unchecked', render: () => <SampleCheckbox /> },
    { id: 'checked', render: () => <SampleCheckbox defaultSelected /> },
    { id: 'disabled', render: () => <SampleCheckbox isDisabled /> },
    { id: 'disabled-checked', render: () => <SampleCheckbox isDisabled defaultSelected /> },
    { id: 'with-description', render: () => <WithDescriptionCheckbox /> },
    { id: 'long-label', render: () => <LongLabelCheckbox /> },
    { id: 'required-invalid', render: () => <RequiredInvalidCheckbox /> },
    { id: 'server-error', render: () => <ServerErrorCheckbox /> },
  ],
} satisfies CatalogEntry;
