// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { Alert } from './Alert';

function InfoAlertSample() {
  const { t } = useTranslation();
  return (
    <Alert tone="info" title={t('catalog.sample.alertInfoTitle')}>
      {t('catalog.sample.alertInfoBody')}
    </Alert>
  );
}

function WarningAlertSample() {
  const { t } = useTranslation();
  return (
    <Alert tone="warning" title={t('catalog.sample.alertWarningTitle')}>
      {t('catalog.sample.alertWarningBody')}
    </Alert>
  );
}

function CriticalAlertSample() {
  const { t } = useTranslation();
  return (
    <Alert tone="critical" title={t('catalog.sample.alertCriticalTitle')}>
      {t('catalog.sample.alertCriticalBody')}
    </Alert>
  );
}

function WithActionAlertSample() {
  const { t } = useTranslation();
  return (
    <Alert
      tone="warning"
      title={t('catalog.sample.alertWarningTitle')}
      action={
        <Button variant="secondary" data-testid="alert-sample-action">
          {t('catalog.sample.alertActionLabel')}
        </Button>
      }
    >
      {t('catalog.sample.alertWarningBody')}
    </Alert>
  );
}

function DismissibleAlertSample() {
  const { t } = useTranslation();
  const [visible, setVisible] = useState(true);
  const triggerRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!visible) {
      triggerRef.current?.focus();
    }
  }, [visible]);

  if (!visible) {
    return (
      <Button
        ref={triggerRef}
        variant="secondary"
        data-testid="alert-show-again"
        onPress={() => {
          setVisible(true);
        }}
      >
        {t('catalog.sample.alertShowAgain')}
      </Button>
    );
  }

  return (
    <Alert
      tone="info"
      title={t('catalog.sample.alertInfoTitle')}
      onDismiss={() => {
        setVisible(false);
      }}
    >
      {t('catalog.sample.alertInfoBody')}
    </Alert>
  );
}

export default {
  name: 'Alert',
  states: [
    { id: 'info', render: () => <InfoAlertSample /> },
    { id: 'warning', render: () => <WarningAlertSample /> },
    { id: 'critical', render: () => <CriticalAlertSample /> },
    { id: 'with-action', render: () => <WithActionAlertSample /> },
    { id: 'dismissible', render: () => <DismissibleAlertSample /> },
  ],
} satisfies CatalogEntry;
