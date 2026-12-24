// Catalog entry files export a CatalogEntry object, not components for Fast Refresh.
/* eslint-disable react-refresh/only-export-components */
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

import type { CatalogEntry } from '../../catalog/entry';
import { Button } from '../Button/Button';
import { Alert, type AlertTone } from './Alert';

const dismissibleSampleKeys = {
  info: {
    title: 'catalog.sample.alertInfoTitle',
    body: 'catalog.sample.alertInfoBody',
  },
  warning: {
    title: 'catalog.sample.alertWarningTitle',
    body: 'catalog.sample.alertWarningBody',
  },
  critical: {
    title: 'catalog.sample.alertCriticalTitle',
    body: 'catalog.sample.alertCriticalBody',
  },
} as const satisfies Record<AlertTone, { title: string; body: string }>;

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

function WithActionAlertSample({ tone }: { tone: AlertTone }) {
  const { t } = useTranslation();
  const sampleKeys = dismissibleSampleKeys[tone];
  return (
    <Alert
      tone={tone}
      title={t(sampleKeys.title)}
      action={
        <Button variant="secondary" data-testid="alert-sample-action">
          {t('catalog.sample.alertActionLabel')}
        </Button>
      }
    >
      {t(sampleKeys.body)}
    </Alert>
  );
}

function DismissibleAlertSample({ tone }: { tone: AlertTone }) {
  const { t } = useTranslation();
  const [visible, setVisible] = useState(true);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const sampleKeys = dismissibleSampleKeys[tone];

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
      tone={tone}
      title={t(sampleKeys.title)}
      onDismiss={() => {
        setVisible(false);
      }}
    >
      {t(sampleKeys.body)}
    </Alert>
  );
}

export default {
  name: 'Alert',
  states: [
    { id: 'info', render: () => <InfoAlertSample /> },
    { id: 'warning', render: () => <WarningAlertSample /> },
    { id: 'critical', render: () => <CriticalAlertSample /> },
    { id: 'with-action', render: () => <WithActionAlertSample tone="warning" /> },
    { id: 'with-action-critical', render: () => <WithActionAlertSample tone="critical" /> },
    { id: 'dismissible', render: () => <DismissibleAlertSample tone="info" /> },
    { id: 'dismissible-warning', render: () => <DismissibleAlertSample tone="warning" /> },
    { id: 'dismissible-critical', render: () => <DismissibleAlertSample tone="critical" /> },
  ],
} satisfies CatalogEntry;
