import { describe, expect, onTestFinished, test, vi } from 'vitest';
import { render } from 'vitest-browser-react';

import { AppProviders } from '../../app/AppProviders';
import { createI18n, syncDocumentLanguage } from '../../i18n';
import { expectNoAxeViolations } from '../../test/axe';
import { NumberField } from './NumberField';
import { NumberFieldObject } from './NumberField.po';

function syncLangForTest(i18n: ReturnType<typeof createI18n>) {
  const previousLang = document.documentElement.lang;
  const stopSync = syncDocumentLanguage(i18n);
  onTestFinished(() => {
    stopSync();
    document.documentElement.lang = previousLang;
  });
}

describe('NumberField locale plumbing', () => {
  test('formats value with Polish decimal separator and updates when language switches at runtime', async () => {
    const i18n = createI18n('pl');
    syncLangForTest(i18n);
    const plLabel = i18n.t('catalog.sample.numberFieldInsulinLabel');
    const plUnit = i18n.t('common.unit.insulin');
    const expectedPl = new Intl.NumberFormat('pl', { useGrouping: false }).format(1.5);
    const expectedEn = new Intl.NumberFormat('en', { useGrouping: false }).format(1.5);

    const screen = await render(
      <AppProviders i18n={i18n}>
        <NumberField label={plLabel} unit={plUnit} minValue={0} step={0.1} defaultValue={1.5} />
      </AppProviders>,
    );

    const plField = NumberFieldObject.find(screen.locator, { label: plLabel, unit: plUnit });
    await plField.expectAccessible();
    await plField.expectValue(expectedPl);
    await expectNoAxeViolations(screen.container);

    await i18n.changeLanguage('en');
    await plField.expectValue(expectedEn);
    await expectNoAxeViolations(screen.container);
  });

  test('in pl, typing 5.5 produces numeric 5.5 and displays the Polish decimal format', async () => {
    const onChange = vi.fn();
    const i18n = createI18n('pl');
    syncLangForTest(i18n);
    const label = i18n.t('catalog.sample.numberFieldMmolLabel');
    const unit = i18n.t('common.unit.mmol');
    const expectedPl = new Intl.NumberFormat('pl', { useGrouping: false }).format(5.5);

    const screen = await render(
      <AppProviders i18n={i18n}>
        <NumberField label={label} unit={unit} minValue={0} step={0.1} onChange={onChange} />
      </AppProviders>,
    );

    const field = NumberFieldObject.find(screen.locator, { label, unit });
    await field.type('5.5');
    await field.blur();

    expect(onChange).toHaveBeenLastCalledWith(5.5);
    await field.expectValue(expectedPl);
    await expectNoAxeViolations(screen.container);
  });
});
