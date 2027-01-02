import { useTranslation } from 'react-i18next';

import { Button } from '../../../components/Button/Button';
import { Card } from '../../../components/Card/Card';
import { EmptyState } from '../../../components/EmptyState/EmptyState';
import { Form } from '../../../components/Form/Form';
import { NumberField } from '../../../components/NumberField/NumberField';
import { Pill } from '../../../components/Pill/Pill';
import { RadioGroup } from '../../../components/RadioGroup/RadioGroup';
import { Select } from '../../../components/Select/Select';
import { Table, type TableColumn } from '../../../components/Table/Table';
import { TextField } from '../../../components/TextField/TextField';
import type { GlucoseUnit } from '../../../glucose/format';
import { TREATMENT_LOG, treatmentTotals, type TreatmentRow } from '../data';
import { PrototypeShell } from '../PrototypeShell';

/** The event type the form starts with: the most common entry, carbs with insulin. */
const DEFAULT_EVENT_TYPE = 'meal-bolus';
const WHEN_NOW = 'now';

export interface TreatmentsScreenProps {
  unit?: GlucoseUnit;
}

/**
 * Design prototype of the treatments screen: the add form next to today's list. On a phone the form comes
 * first; in the product it opens in a `Sheet` (#517). Nothing is saved, and no amount is ever prefilled.
 */
export function TreatmentsScreen({ unit = 'mg/dL' }: TreatmentsScreenProps) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const number = new Intl.NumberFormat(locale, { maximumFractionDigits: 1 });
  const time = new Intl.DateTimeFormat(locale, {
    hour: '2-digit',
    minute: '2-digit',
    timeZone: 'UTC',
  });
  const totals = treatmentTotals(TREATMENT_LOG);
  const amount = (value: number | undefined, unitText: string) =>
    value === undefined
      ? t('glucose.noReading')
      : t('catalog.prototype.amount', { amount: number.format(value), unit: unitText });

  const eventTypes = [
    { id: DEFAULT_EVENT_TYPE, label: t('catalog.prototype.treatments.kind.mealBolus') },
    { id: 'correction-bolus', label: t('catalog.prototype.treatments.kind.correctionBolus') },
    { id: 'carbs', label: t('catalog.prototype.treatments.kind.carbs') },
    { id: 'temp-target', label: t('catalog.prototype.treatments.kind.tempTarget') },
    { id: 'site-change', label: t('catalog.prototype.treatments.kind.siteChange') },
    { id: 'sensor-change', label: t('catalog.prototype.treatments.kind.sensorChange') },
    { id: 'note', label: t('catalog.prototype.treatments.kind.note') },
  ];
  const whenOptions = [
    { id: WHEN_NOW, label: t('catalog.prototype.treatments.whenNow') },
    { id: 'earlier', label: t('catalog.prototype.treatments.whenEarlier') },
  ];

  const columns: TableColumn<TreatmentRow>[] = [
    {
      id: 'time',
      label: t('catalog.prototype.treatments.time'),
      cell: (row) => time.format(row.at),
    },
    {
      id: 'kind',
      label: t('catalog.prototype.treatments.eventType'),
      cell: (row) => t(`catalog.prototype.treatments.kind.${row.kind}`),
    },
    {
      id: 'carbs',
      label: t('catalog.prototype.carbs'),
      align: 'end',
      cell: (row) => amount(row.carbs, t('common.unit.carbs')),
    },
    {
      id: 'insulin',
      label: t('catalog.prototype.insulin'),
      align: 'end',
      cell: (row) => amount(row.insulin, t('common.unit.insulin')),
    },
    {
      id: 'note',
      label: t('catalog.prototype.treatments.note'),
      cell: (row) =>
        row.note === undefined
          ? t('glucose.noReading')
          : t(`catalog.prototype.treatments.sampleNote.${row.note}`),
    },
  ];

  return (
    <PrototypeShell current="treatments" title={t('pages.treatments.title')}>
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
        <Card heading={t('catalog.prototype.addTreatment')} landmark data-testid="prototype-add">
          <Form onSubmit={() => undefined} data-testid="prototype-add-form">
            <div className="flex w-full flex-col gap-4">
              <Select
                label={t('catalog.prototype.treatments.eventType')}
                defaultValue={DEFAULT_EVENT_TYPE}
                data-testid="prototype-event-type"
                items={eventTypes}
              />
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <NumberField
                  label={t('catalog.prototype.carbs')}
                  unit={t('common.unit.carbs')}
                  minValue={0}
                  data-testid="prototype-carbs"
                />
                <NumberField
                  label={t('catalog.prototype.insulin')}
                  unit={t('common.unit.insulin')}
                  minValue={0}
                  data-testid="prototype-insulin"
                />
              </div>
              <NumberField
                label={t('catalog.prototype.treatments.meterGlucose')}
                description={t('catalog.prototype.treatments.meterGlucoseHelp')}
                unit={unit === 'mmol/L' ? t('common.unit.mmol') : t('common.unit.mgdl')}
                minValue={0}
                data-testid="prototype-meter-glucose"
              />
              <RadioGroup
                label={t('catalog.prototype.treatments.when')}
                orientation="horizontal"
                defaultValue={WHEN_NOW}
                data-testid="prototype-when"
                items={whenOptions}
              />
              <TextField
                label={t('catalog.prototype.treatments.note')}
                data-testid="prototype-note"
              />
              <div className="flex flex-wrap gap-2">
                <Button type="submit" data-testid="prototype-save">
                  {t('common.action.save')}
                </Button>
                <Button variant="quiet" type="reset" data-testid="prototype-cancel">
                  {t('common.action.cancel')}
                </Button>
              </div>
            </div>
          </Form>
        </Card>

        <div className="min-w-0 lg:col-span-2">
          <Card heading={t('catalog.prototype.treatments.today')} landmark>
            <div className="flex flex-col gap-3">
              <div className="flex flex-wrap gap-2">
                <Pill label={t('catalog.prototype.carbs')}>
                  {amount(totals.carbs, t('common.unit.carbs'))}
                </Pill>
                <Pill label={t('catalog.prototype.insulin')}>
                  {amount(totals.insulin, t('common.unit.insulin'))}
                </Pill>
              </div>
              <Table
                aria-label={t('catalog.prototype.treatments.today')}
                columns={columns}
                items={TREATMENT_LOG}
                emptyState={<EmptyState title={t('catalog.prototype.treatments.empty')} />}
                data-testid="prototype-treatments-table"
              />
            </div>
          </Card>
        </div>
      </div>
    </PrototypeShell>
  );
}
