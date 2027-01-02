import { useId } from 'react';
import { useTranslation } from 'react-i18next';

import { Alert } from '../../../components/Alert/Alert';
import { Button } from '../../../components/Button/Button';
import { Card } from '../../../components/Card/Card';
import { Dialog, DialogTrigger } from '../../../components/Dialog/Dialog';
import { Heading } from '../../../components/Heading/Heading';
import { Pill } from '../../../components/Pill/Pill';
import { Select } from '../../../components/Select/Select';
import { Text } from '../../../components/Text/Text';
import { TextField } from '../../../components/TextField/TextField';
import { useToast } from '../../../components/Toast/useToast';

/** Option ids are kebab-case (they become test ids). */
const DEFAULT_RANGE = '3h';

export interface ThemeSampleProps {
  /** Also renders the parts a second time inside `data-theme="example"`, to show a theme on a subtree. */
  withSubtree?: boolean;
}

/**
 * One screen with every kind of component that has component variables (src/styles.css): buttons, fields, a
 * card, an alert, a pill, a dialog and a toast. Pick a theme in the catalog to compare them; e.g. the
 * round-buttons demo changes every button here (including those in the dialog, alert and toast) and nothing else.
 */
export function ThemeSample({ withSubtree = false }: ThemeSampleProps) {
  const { t } = useTranslation();

  return (
    <main
      data-testid="theme-sample"
      className="mx-auto flex min-h-dvh max-w-3xl flex-col gap-6 bg-surface p-6 font-body text-on-surface"
    >
      <Heading level={1} data-testid="theme-sample-title">
        {t('catalog.prototype.themeSample.title')}
      </Heading>
      <ThemeSampleParts
        data-testid="theme-sample-default"
        heading={t('catalog.prototype.themeSample.current')}
      />
      {withSubtree && (
        <div data-theme="example" className="rounded-md bg-surface p-4 text-on-surface">
          <ThemeSampleParts
            data-testid="theme-sample-subtree"
            heading={t('catalog.prototype.themeSample.subtree')}
          />
        </div>
      )}
    </main>
  );
}

interface ThemeSamplePartsProps {
  heading: string;
  'data-testid': string;
}

function ThemeSampleParts({ heading, 'data-testid': testId }: ThemeSamplePartsProps) {
  const { t } = useTranslation();
  const toast = useToast();
  const headingId = useId();
  const ranges = [1, 3, 6].map((count) => ({
    id: `${String(count)}h`,
    label: t('catalog.sample.selectRangeHours', { count }),
  }));

  return (
    <section data-testid={testId} aria-labelledby={headingId} className="flex flex-col gap-4">
      <Heading level={2} id={headingId} data-testid="theme-sample-heading">
        {heading}
      </Heading>
      <Card heading={t('catalog.sample.cardHeading')} headingLevel={3}>
        <div className="flex flex-col gap-4">
          <TextField label={t('catalog.sample.textFieldLabel')} />
          <Select
            label={t('catalog.sample.selectLabel')}
            items={ranges}
            defaultValue={DEFAULT_RANGE}
          />
          <div className="flex flex-wrap items-center gap-2">
            <Button data-testid="theme-sample-save">{t('common.action.save')}</Button>
            <Button variant="secondary" data-testid="theme-sample-cancel">
              {t('common.action.cancel')}
            </Button>
            <Pill label={t('catalog.sample.pillSensorLabel')}>
              {t('catalog.sample.pillSensorValue')}
            </Pill>
          </div>
        </div>
      </Card>
      <Alert
        tone="info"
        title={t('catalog.sample.alertInfoTitle')}
        action={
          <Button variant="secondary" data-testid="theme-sample-alert-action">
            {t('catalog.sample.alertActionLabel')}
          </Button>
        }
      >
        {t('catalog.sample.alertInfoBody')}
      </Alert>
      <div className="flex flex-wrap gap-2">
        <DialogTrigger>
          <Button variant="secondary" data-testid="theme-sample-open-dialog">
            {t('catalog.sample.dialogOpen')}
          </Button>
          <Dialog
            title={t('catalog.sample.dialogTitle')}
            actions={({ close }) => (
              <>
                <Button variant="secondary" data-testid="dialog-cancel" onPress={close}>
                  {t('common.action.cancel')}
                </Button>
                <Button data-testid="dialog-save" onPress={close}>
                  {t('common.action.save')}
                </Button>
              </>
            )}
          >
            <Text>{t('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
        <Button
          variant="secondary"
          data-testid="theme-sample-show-toast"
          onPress={() => {
            toast.show({
              tone: 'info',
              title: t('catalog.sample.toastInfoTitle'),
              description: t('catalog.sample.toastInfoDescription'),
            });
          }}
        >
          {t('catalog.sample.toastInfoTrigger')}
        </Button>
      </div>
    </section>
  );
}
