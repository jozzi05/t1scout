// The design prototypes (docs/design/README.md): every direction × screen × colour scheme renders, passes axe
// (contrast on real screens, reflow at 320 px) and saves the screenshot the design document shows. Then the
// Glucose states and the figures that must agree with the chart, and the theme sample in each component-variable
// theme: the before/after pictures of a theme that changes one component variable.
import type { ReactNode } from 'react';
import { describe, onTestFinished, test } from 'vitest';

import { colorSchemeKey } from '../../theme/colorScheme';
import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { expectDocumentTheme } from '../CatalogPage.po';
import { catalogStatePreviewPath } from '../entry';
import { applyCatalogTheme, type CatalogTheme } from '../theme';
import { GlucoseScreen } from './GlucoseScreen/GlucoseScreen';
import { PrototypeScreenObject } from './PrototypeScreen.po';
import { ReportScreen } from './ReportScreen/ReportScreen';
import { SettingsScreen } from './SettingsScreen/SettingsScreen';
import { ThemeSample } from './ThemeSample/ThemeSample';
import { ThemeSampleObject } from './ThemeSample/ThemeSample.po';
import { TreatmentsScreen } from './TreatmentsScreen/TreatmentsScreen';

type Scheme = 'light' | 'dark';

/**
 * Selects the direction and the colour scheme on `<html>` before rendering (the scheme also as the stored
 * preference, so the shell's theme choice shows it), and removes both when the test ends.
 */
function useDirection(theme: CatalogTheme, scheme: Scheme) {
  applyCatalogTheme(theme);
  document.documentElement.dataset.colorScheme = scheme;
  localStorage.setItem(colorSchemeKey, scheme);
  onTestFinished(() => {
    applyCatalogTheme('calm');
    delete document.documentElement.dataset.colorScheme;
    localStorage.removeItem(colorSchemeKey);
  });
}

const glucoseChartLabel = en('catalog.prototype.glucose.chartLabel');
const reportChartLabel = en('catalog.prototype.report.chartLabel');

/** Each screen, its page title, and what it waits for before the checks (the chart's plot, if it has one). */
const SCREENS: Record<
  'glucose' | 'treatments' | 'report' | 'settings',
  { ui: () => ReactNode; title: string; ready: (screen: PrototypeScreenObject) => Promise<void> }
> = {
  glucose: {
    ui: () => <GlucoseScreen />,
    title: en('pages.dashboard.title'),
    ready: (screen) => screen.chart(glucoseChartLabel).waitForPlot(),
  },
  treatments: {
    ui: () => <TreatmentsScreen />,
    title: en('pages.treatments.title'),
    ready: () => Promise.resolve(),
  },
  report: {
    ui: () => <ReportScreen />,
    title: en('pages.reports.title'),
    ready: (screen) => screen.chart(reportChartLabel).waitForPlot(),
  },
  settings: {
    ui: () => <SettingsScreen />,
    title: en('pages.settings.title'),
    ready: () => Promise.resolve(),
  },
};

describe('every direction and screen', () => {
  // `attribute`: what `<html data-theme>` must still hold after rendering (none for the default direction).
  test.each([
    { theme: 'calm', attribute: undefined, screen: 'glucose', scheme: 'light' },
    { theme: 'calm', attribute: undefined, screen: 'glucose', scheme: 'dark' },
    { theme: 'calm', attribute: undefined, screen: 'treatments', scheme: 'light' },
    { theme: 'calm', attribute: undefined, screen: 'treatments', scheme: 'dark' },
    { theme: 'calm', attribute: undefined, screen: 'report', scheme: 'light' },
    { theme: 'calm', attribute: undefined, screen: 'report', scheme: 'dark' },
    { theme: 'calm', attribute: undefined, screen: 'settings', scheme: 'light' },
    { theme: 'calm', attribute: undefined, screen: 'settings', scheme: 'dark' },
    { theme: 'signal', attribute: 'signal', screen: 'glucose', scheme: 'light' },
    { theme: 'signal', attribute: 'signal', screen: 'glucose', scheme: 'dark' },
    { theme: 'signal', attribute: 'signal', screen: 'treatments', scheme: 'light' },
    { theme: 'signal', attribute: 'signal', screen: 'treatments', scheme: 'dark' },
    { theme: 'signal', attribute: 'signal', screen: 'report', scheme: 'light' },
    { theme: 'signal', attribute: 'signal', screen: 'report', scheme: 'dark' },
    { theme: 'signal', attribute: 'signal', screen: 'settings', scheme: 'light' },
    { theme: 'signal', attribute: 'signal', screen: 'settings', scheme: 'dark' },
    { theme: 'warm', attribute: 'warm', screen: 'glucose', scheme: 'light' },
    { theme: 'warm', attribute: 'warm', screen: 'glucose', scheme: 'dark' },
    { theme: 'warm', attribute: 'warm', screen: 'treatments', scheme: 'light' },
    { theme: 'warm', attribute: 'warm', screen: 'treatments', scheme: 'dark' },
    { theme: 'warm', attribute: 'warm', screen: 'report', scheme: 'light' },
    { theme: 'warm', attribute: 'warm', screen: 'report', scheme: 'dark' },
    { theme: 'warm', attribute: 'warm', screen: 'settings', scheme: 'light' },
    { theme: 'warm', attribute: 'warm', screen: 'settings', scheme: 'dark' },
    { theme: 'example', attribute: 'example', screen: 'glucose', scheme: 'light' },
    { theme: 'example', attribute: 'example', screen: 'glucose', scheme: 'dark' },
    { theme: 'example', attribute: 'example', screen: 'treatments', scheme: 'light' },
    { theme: 'example', attribute: 'example', screen: 'treatments', scheme: 'dark' },
    { theme: 'example', attribute: 'example', screen: 'report', scheme: 'light' },
    { theme: 'example', attribute: 'example', screen: 'report', scheme: 'dark' },
    { theme: 'example', attribute: 'example', screen: 'settings', scheme: 'light' },
    { theme: 'example', attribute: 'example', screen: 'settings', scheme: 'dark' },
  ] as const)('$theme-$screen-$scheme', async ({ theme, attribute, screen, scheme }) => {
    useDirection(theme, scheme);
    await renderWithProviders(SCREENS[screen].ui());

    const prototype = PrototypeScreenObject.find();
    await SCREENS[screen].ready(prototype);
    await prototype.expectAccessible();
    await prototype.expectTitle(SCREENS[screen].title);
    expectDocumentTheme(attribute);

    await expectNoAxeViolations();
    await screenshot();
  });
});

describe('Glucose screen', () => {
  test('default: the header shows the chart’s last reading with its trend, change and age', async () => {
    await renderWithProviders(<GlucoseScreen />);

    const prototype = PrototypeScreenObject.find();
    await prototype.chart(glucoseChartLabel).waitForPlot();
    const name = en('glucose.valueLabel', {
      value: '118',
      unit: en('common.unit.mgdl'),
      range: en('glucose.range.inRange'),
    });
    await prototype.current(name).expectAccessible();
    await prototype.chartLast(name).expectAccessible();
    await prototype.expectTrendAndDelta(
      en('catalog.prototype.glucose.delta', { delta: '-4', unit: en('common.unit.mgdl') }),
    );
    await prototype
      .addTreatmentLink(catalogStatePreviewPath('TreatmentsScreen', 'default'))
      .expectAccessible();

    await expectNoAxeViolations();
  });

  test('urgent low: the alarm with both actions, in mmol/L, and no treatment after the clock', async () => {
    await renderWithProviders(<GlucoseScreen scenario="urgent-low" unit="mmol/L" />);

    const prototype = PrototypeScreenObject.find();
    const chart = prototype.chart(glucoseChartLabel);
    await chart.waitForPlot();
    const alarm = prototype.alert('prototype-alarm');
    await alarm.expectAccessible();
    await alarm.expectTone('critical');
    await alarm.expectTitle('critical', en('catalog.prototype.glucose.alarmTitle'));
    await alarm.expectBody(
      en('catalog.prototype.glucose.alarmBody', {
        value: '2.7',
        unit: en('common.unit.mmol'),
        count: 2,
      }),
    );
    await alarm
      .action('prototype-alarm-acknowledge', en('catalog.prototype.glucose.acknowledge'))
      .expectAccessible();
    await alarm
      .action('prototype-alarm-snooze', en('catalog.prototype.glucose.snooze'))
      .expectAccessible();
    const name = en('glucose.valueLabel', {
      value: '2.7',
      unit: en('common.unit.mmol'),
      range: en('glucose.range.urgentLow'),
    });
    await prototype.current(name).expectAccessible();
    await prototype.chartLast(name).expectAccessible();
    await chart.treatments().toggle();
    await chart.treatmentsTable().expectRowOrder(['t-correction', 't-meal']);
    await prototype.expectNoChartTreatment('t-snack');

    await expectNoAxeViolations();
    await screenshot();
  });

  test('stale: the last value marked stale with its age, no trend or change, and a warning', async () => {
    await renderWithProviders(<GlucoseScreen scenario="stale" />);

    const prototype = PrototypeScreenObject.find();
    await prototype.chart(glucoseChartLabel).waitForPlot();
    const stale = prototype.alert('prototype-stale');
    await stale.expectAccessible();
    await stale.expectTitle('warning', en('catalog.prototype.glucose.staleTitle', { count: 25 }));
    await prototype
      .current(
        en('glucose.valueLabelStale', {
          value: '96',
          unit: en('common.unit.mgdl'),
          range: en('glucose.range.inRange'),
        }),
      )
      .expectAccessible();
    await prototype.expectNoTrendOrDelta();
    await prototype.expectNoDeviceValues();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('no data: no reading, no trend or change, and a warning that nothing has arrived', async () => {
    await renderWithProviders(<GlucoseScreen scenario="no-data" />);

    const prototype = PrototypeScreenObject.find();
    const noData = prototype.alert('prototype-no-data');
    await noData.expectAccessible();
    await noData.expectTitle('warning', en('catalog.prototype.glucose.noDataTitle'));
    await noData.expectBody(en('catalog.prototype.glucose.noDataBody'));
    await prototype.current(en('glucose.noReadingLabel')).expectAccessible();
    await prototype.expectNoTrendOrDelta();
    await prototype.expectNoDeviceValues();

    await expectNoAxeViolations();
    await screenshot();
  });
});

describe('Report screen', () => {
  test('the time-in-range table and the chart summary count the same readings', async () => {
    await renderWithProviders(<ReportScreen />);

    const prototype = PrototypeScreenObject.find();
    await prototype.chart(reportChartLabel).waitForPlot();
    const ranges = prototype.rangesTable();
    await ranges.expectAccessible();
    await ranges.expectRowOrder(['urgent-high', 'high', 'in-range', 'low', 'urgent-low']);
    await ranges.expectCellText('in-range', 'share', '60%');
    await ranges.expectCellText(
      'in-range',
      'limits',
      en('catalog.prototype.report.fromTo', {
        from: '3.9',
        to: '10.0',
        unit: en('common.unit.mmol'),
      }),
    );
    await ranges.expectCellText(
      'in-range',
      'target',
      en('catalog.prototype.report.targetAtLeast', { percent: '70%' }),
    );
    await prototype.expectChartShare(
      'in-range',
      en('glucoseChart.rangeShare', { range: en('glucose.range.inRange'), percent: '60%' }),
    );

    await expectNoAxeViolations();
  });
});

describe('Settings screen', () => {
  test('choosing mmol/L shows the alarm limits in mmol/L', async () => {
    await renderWithProviders(<SettingsScreen />);

    const prototype = PrototypeScreenObject.find();
    await prototype
      .limit('prototype-low', en('catalog.prototype.settings.low'), en('common.unit.mgdl'))
      .expectValue('80');
    await prototype.unit().choose('mmol');
    const low = prototype.limit(
      'prototype-low',
      en('catalog.prototype.settings.low'),
      en('common.unit.mmol'),
    );
    await low.expectAccessible();
    await low.expectValue('4.4');
    await prototype.unit().expectOptionChecked('mmol', true);

    await expectNoAxeViolations();
  });
});

/** Selects a catalog theme on `<html>` in the colour scheme of the test setup, and removes it when the test ends. */
function useTheme(theme: CatalogTheme) {
  applyCatalogTheme(theme);
  onTestFinished(() => {
    applyCatalogTheme('calm');
  });
}

describe('Theme sample', () => {
  // `calm` is the default; `round-buttons` changes only `--button-radius`; `example` changes shape and colours.
  const themes = [
    { theme: 'calm', attribute: undefined },
    { theme: 'round-buttons', attribute: 'round-buttons' },
    { theme: 'example', attribute: 'example' },
  ] as const;

  test.each(themes)('$theme: the page', async ({ theme, attribute }) => {
    useTheme(theme);
    await renderWithProviders(<ThemeSample />);

    const sample = ThemeSampleObject.find();
    await sample.expectAccessible();
    await sample.current().expectAccessible();
    expectDocumentTheme(attribute);

    await expectNoAxeViolations();
    await screenshot();
  });

  test.each(themes)('$theme: the dialog open', async ({ theme }) => {
    useTheme(theme);
    await renderWithProviders(<ThemeSample />);

    const dialog = await ThemeSampleObject.find().current().openDialog();
    await dialog.expectOpen();
    await dialog.expectAccessible();
    await dialog.action('dialog-cancel', en('common.action.cancel')).expectAccessible();
    await dialog.action('dialog-save', en('common.action.save')).expectAccessible();

    await expectNoAxeViolations();
    await screenshot();
  });

  test.each(themes)('$theme: a toast shown', async ({ theme }) => {
    useTheme(theme);
    await renderWithProviders(<ThemeSample />);

    const region = await ThemeSampleObject.find().current().showToast();
    await region.expectAccessible();
    await region.expectContainsTitle(en('catalog.sample.toastInfoTitle'));
    await region.toast().expectAccessible();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('subtree: the example theme on one section, the default around it', async () => {
    await renderWithProviders(<ThemeSample withSubtree />);

    const sample = ThemeSampleObject.find();
    await sample.expectAccessible();
    await sample.current().expectAccessible();
    await sample.subtree().expectAccessible();
    expectDocumentTheme(undefined);

    await expectNoAxeViolations();
    await screenshot();
  });
});
