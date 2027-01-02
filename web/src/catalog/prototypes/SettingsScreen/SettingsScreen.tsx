import { useState } from 'react';
import { useTranslation } from 'react-i18next';

import { Alert } from '../../../components/Alert/Alert';
import { Button } from '../../../components/Button/Button';
import { Card } from '../../../components/Card/Card';
import { Checkbox } from '../../../components/Checkbox/Checkbox';
import { Form } from '../../../components/Form/Form';
import { NumberField } from '../../../components/NumberField/NumberField';
import { RadioGroup } from '../../../components/RadioGroup/RadioGroup';
import { Switch } from '../../../components/Switch/Switch';
import { DEFAULT_THRESHOLDS, toDisplay, type GlucoseUnit } from '../../../glucose/format';
import { PrototypeShell } from '../PrototypeShell';

const MMOL: GlucoseUnit = 'mmol/L';
/** Option ids are kebab-case (they become test ids), so the units get their own. */
const UNIT_IDS = { mgdl: 'mgdl', mmol: 'mmol' };
const CLOCK_24 = '24';
const SOUND_FIELD = 'sound';

/**
 * Design prototype of the settings screen: display choices, alarm limits as a form with Save, and the
 * switches that apply at once. Only the unit choice is live: the alarm limits follow it. Nothing is saved.
 */
export function SettingsScreen() {
  const { t } = useTranslation();
  const [unit, setUnit] = useState<GlucoseUnit>('mg/dL');
  const unitText = unit === 'mmol/L' ? t('common.unit.mmol') : t('common.unit.mgdl');
  const step = unit === 'mmol/L' ? 0.1 : 1;
  const units = [
    { id: UNIT_IDS.mgdl, label: t('common.unit.mgdl') },
    { id: UNIT_IDS.mmol, label: t('common.unit.mmol') },
  ];
  const clocks = [
    { id: CLOCK_24, label: t('catalog.prototype.settings.clock24') },
    { id: '12', label: t('catalog.prototype.settings.clock12') },
  ];

  return (
    <PrototypeShell current="settings" title={t('pages.settings.title')}>
      <Alert
        tone="warning"
        data-testid="prototype-legacy-secret"
        title={t('catalog.prototype.settings.secretTitle')}
        action={
          <Button variant="secondary" data-testid="prototype-replace-secret">
            {t('catalog.prototype.settings.secretAction')}
          </Button>
        }
      >
        {t('catalog.prototype.settings.secretBody')}
      </Alert>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Card heading={t('catalog.prototype.settings.display')} landmark>
          <div className="flex flex-col gap-4">
            <RadioGroup
              label={t('catalog.prototype.settings.unit')}
              description={t('catalog.prototype.settings.unitHelp')}
              value={unit === MMOL ? UNIT_IDS.mmol : UNIT_IDS.mgdl}
              onChange={(value) => {
                setUnit(value === UNIT_IDS.mmol ? MMOL : 'mg/dL');
              }}
              data-testid="prototype-unit"
              items={units}
            />
            <RadioGroup
              label={t('catalog.prototype.settings.clock')}
              defaultValue={CLOCK_24}
              data-testid="prototype-clock"
              items={clocks}
            />
          </div>
        </Card>

        <Card heading={t('catalog.prototype.settings.alarms')} landmark>
          {/* Remounted on a unit change, so the fields show the limits in the chosen unit. */}
          <Form key={unit} onSubmit={() => undefined} data-testid="prototype-alarm-form">
            <div className="flex w-full flex-col gap-4">
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                <NumberField
                  label={t('catalog.prototype.settings.urgentHigh')}
                  unit={unitText}
                  step={step}
                  minValue={0}
                  defaultValue={toDisplay(DEFAULT_THRESHOLDS.bgHigh, unit)}
                  data-testid="prototype-urgent-high"
                />
                <NumberField
                  label={t('catalog.prototype.settings.high')}
                  unit={unitText}
                  step={step}
                  minValue={0}
                  defaultValue={toDisplay(DEFAULT_THRESHOLDS.bgTargetTop, unit)}
                  data-testid="prototype-high"
                />
                <NumberField
                  label={t('catalog.prototype.settings.low')}
                  unit={unitText}
                  step={step}
                  minValue={0}
                  defaultValue={toDisplay(DEFAULT_THRESHOLDS.bgTargetBottom, unit)}
                  data-testid="prototype-low"
                />
                <NumberField
                  label={t('catalog.prototype.settings.urgentLow')}
                  unit={unitText}
                  step={step}
                  minValue={0}
                  defaultValue={toDisplay(DEFAULT_THRESHOLDS.bgLow, unit)}
                  data-testid="prototype-urgent-low"
                />
              </div>
              <NumberField
                label={t('catalog.prototype.settings.staleAfter')}
                description={t('catalog.prototype.settings.staleAfterHelp')}
                unit={t('catalog.prototype.settings.minutes')}
                minValue={1}
                defaultValue={15}
                data-testid="prototype-stale-after"
              />
              <Checkbox
                defaultSelected
                name={SOUND_FIELD}
                data-testid="prototype-sound"
                label={t('catalog.prototype.settings.sound')}
              />
              <div>
                <Button type="submit" data-testid="prototype-save">
                  {t('common.action.save')}
                </Button>
              </div>
            </div>
          </Form>
        </Card>

        <div className="lg:col-span-2">
          <Card heading={t('catalog.prototype.settings.legacy')} landmark>
            <div className="flex flex-col gap-4">
              <Switch
                defaultSelected
                label={t('catalog.prototype.settings.legacyUploads')}
                description={t('catalog.prototype.settings.legacyUploadsHelp')}
                data-testid="prototype-legacy-uploads"
              />
              <Switch
                defaultSelected
                label={t('catalog.prototype.settings.legacyFollowers')}
                description={t('catalog.prototype.settings.legacyFollowersHelp')}
                data-testid="prototype-legacy-followers"
              />
              <Switch
                label={t('catalog.prototype.settings.publicRead')}
                description={t('catalog.prototype.settings.publicReadHelp')}
                data-testid="prototype-public-read"
              />
            </div>
          </Card>
        </div>
      </div>
    </PrototypeShell>
  );
}
