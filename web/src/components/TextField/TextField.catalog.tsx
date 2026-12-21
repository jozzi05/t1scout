// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { TextField, type TextFieldProps } from './TextField';

function SampleTextField(props: Omit<TextFieldProps, 'label'>) {
  const { t } = useTranslation();
  return <TextField {...props} label={t('catalog.sample.textFieldLabel')} />;
}

function RequiredErrorTextField() {
  const { t } = useTranslation();
  return (
    <TextField
      label={t('catalog.sample.textFieldRequiredLabel')}
      isRequired
      isInvalid
      errorMessage={t('catalog.sample.textFieldError')}
    />
  );
}

function PasswordTextField() {
  const { t } = useTranslation();
  return <TextField label={t('catalog.sample.textFieldPasswordLabel')} type="password" />;
}

function WithDescriptionTextField() {
  const { t } = useTranslation();
  return (
    <TextField
      label={t('catalog.sample.textFieldLabel')}
      description={t('catalog.sample.textFieldDescription')}
    />
  );
}

function PrefilledTextField(props: Omit<TextFieldProps, 'label' | 'defaultValue'>) {
  const { t } = useTranslation();
  return (
    <TextField
      {...props}
      label={t('catalog.sample.textFieldLabel')}
      defaultValue={t('catalog.sample.textFieldValue')}
    />
  );
}

export default {
  name: 'TextField',
  states: [
    { id: 'default', render: () => <SampleTextField /> },
    { id: 'with-description', render: () => <WithDescriptionTextField /> },
    { id: 'required-error', render: () => <RequiredErrorTextField /> },
    { id: 'disabled', render: () => <PrefilledTextField isDisabled /> },
    { id: 'read-only', render: () => <PrefilledTextField isReadOnly /> },
    { id: 'password', render: () => <PasswordTextField /> },
  ],
} satisfies CatalogEntry;
