import type { ReactNode } from 'react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Tabs, type TabItem } from './Tabs';
import tabsCatalog from './Tabs.catalog';
import { TabsObject, type TabDefinition } from './Tabs.po';

function PageFixture({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  return (
    <main>
      <h1>{t('catalog.title')}</h1>
      {children}
    </main>
  );
}

const defaultTabDefs: readonly TabDefinition[] = [
  { id: 'day', title: en('catalog.sample.tabDay') },
  { id: 'week', title: en('catalog.sample.tabWeek') },
  { id: 'month', title: en('catalog.sample.tabMonth') },
];

const manyTabDefs: readonly TabDefinition[] = [
  { id: 'day', title: en('catalog.sample.tabDay') },
  { id: 'week', title: en('catalog.sample.tabWeek') },
  { id: 'month', title: en('catalog.sample.tabMonth') },
  { id: 'quarter', title: en('catalog.sample.tabQuarter') },
  { id: 'half-year', title: en('catalog.sample.tabHalfYear') },
  { id: 'year', title: en('catalog.sample.tabYear') },
  { id: 'patterns', title: en('catalog.sample.tabPatterns') },
  { id: 'statistics', title: en('catalog.sample.tabStatistics') },
];

function SampleTabs({
  onSelectionChange,
  defaultSelectedKey,
}: {
  onSelectionChange?: (id: string) => void;
  defaultSelectedKey?: string;
}) {
  const { t } = useTranslation();
  const items: TabItem[] = [
    {
      id: 'day',
      title: t('catalog.sample.tabDay'),
      content: <p>{t('catalog.sample.tabDayBody')}</p>,
    },
    {
      id: 'week',
      title: t('catalog.sample.tabWeek'),
      content: <p>{t('catalog.sample.tabWeekBody')}</p>,
    },
    {
      id: 'month',
      title: t('catalog.sample.tabMonth'),
      content: <p>{t('catalog.sample.tabMonthBody')}</p>,
    },
  ];

  return (
    <PageFixture>
      <Tabs
        label={t('catalog.sample.tabsLabel')}
        items={items}
        {...(defaultSelectedKey !== undefined ? { defaultSelectedKey } : {})}
        {...(onSelectionChange !== undefined ? { onSelectionChange } : {})}
      />
    </PageFixture>
  );
}

function ControlledTabs({ onSelectionChange }: { onSelectionChange: (id: string) => void }) {
  const { t } = useTranslation();
  const [selectedKey, setSelectedKey] = useState('day');
  const items: TabItem[] = [
    {
      id: 'day',
      title: t('catalog.sample.tabDay'),
      content: <p>{t('catalog.sample.tabDayBody')}</p>,
    },
    {
      id: 'week',
      title: t('catalog.sample.tabWeek'),
      content: <p>{t('catalog.sample.tabWeekBody')}</p>,
    },
    {
      id: 'month',
      title: t('catalog.sample.tabMonth'),
      content: <p>{t('catalog.sample.tabMonthBody')}</p>,
    },
  ];

  return (
    <PageFixture>
      <Tabs
        label={t('catalog.sample.tabsLabel')}
        items={items}
        selectedKey={selectedKey}
        onSelectionChange={onSelectionChange}
      />
      <button
        type="button"
        data-testid="parent-select-month"
        onClick={() => {
          setSelectedKey('month');
        }}
      >
        {t('catalog.sample.tabMonth')}
      </button>
    </PageFixture>
  );
}

describe('Tabs', () => {
  describe('catalog states', () => {
    for (const state of tabsCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { locator } = await renderWithProviders(<PageFixture>{state.render()}</PageFixture>);

        const tabs = TabsObject.find(locator, {
          label: en('catalog.sample.tabsLabel'),
          tabs: state.id === 'many' ? manyTabDefs : defaultTabDefs,
        });
        await tabs.expectAccessible();
        await tabs.expectSelected('day');
        await expectNoAxeViolations();
        await screenshot();
      });
    }
  });

  test('TB1: exposes tablist, tabs and selected panel with proper names and ARIA wiring', async () => {
    const { locator } = await renderWithProviders(<SampleTabs />);

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: defaultTabDefs,
    });
    await tabs.expectAccessible();
    await tabs.expectSelected('day');
    await tabs.expectPanelText('day', en('catalog.sample.tabDayBody'));
    await expectNoAxeViolations();
  });

  test('TB2: clicking another tab moves selection, swaps panel and calls onSelectionChange', async () => {
    const onSelectionChange = vi.fn();
    const { locator } = await renderWithProviders(
      <SampleTabs defaultSelectedKey="day" onSelectionChange={onSelectionChange} />,
    );

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: defaultTabDefs,
    });
    await tabs.select('week');
    await tabs.expectSelected('week');
    await tabs.expectPanelText('week', en('catalog.sample.tabWeekBody'));
    expect(onSelectionChange).toHaveBeenCalledTimes(1);
    expect(onSelectionChange).toHaveBeenCalledWith('week');
    await expectNoAxeViolations();
  });

  test('TB3: supports keyboard navigation, wrapping, Home/End and Tab to panel', async () => {
    const { locator } = await renderWithProviders(<SampleTabs />);

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: defaultTabDefs,
    });
    await userEvent.tab();
    await tabs.expectTabFocused('day');
    await tabs.expectSelected('day');

    await userEvent.keyboard('{ArrowRight}');
    await tabs.expectTabFocused('week');
    await tabs.expectSelected('week');

    await userEvent.keyboard('{ArrowRight}');
    await tabs.expectTabFocused('month');
    await tabs.expectSelected('month');

    // Wrap right -> first tab
    await userEvent.keyboard('{ArrowRight}');
    await tabs.expectTabFocused('day');
    await tabs.expectSelected('day');

    // Wrap left -> last tab
    await userEvent.keyboard('{ArrowLeft}');
    await tabs.expectTabFocused('month');
    await tabs.expectSelected('month');

    await userEvent.keyboard('{Home}');
    await tabs.expectTabFocused('day');
    await tabs.expectSelected('day');

    await userEvent.keyboard('{End}');
    await tabs.expectTabFocused('month');
    await tabs.expectSelected('month');

    // Tab moves focus into the active panel; Shift+Tab returns to the selected tab.
    await userEvent.tab();
    await tabs.expectPanelFocused('month');

    await userEvent.tab({ shift: true });
    await tabs.expectTabFocused('month');
  });

  test('TB5: controlled selectedKey calls onSelectionChange and follows parent updates only', async () => {
    const onSelectionChange = vi.fn();
    const { locator } = await renderWithProviders(
      <ControlledTabs onSelectionChange={onSelectionChange} />,
    );

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: defaultTabDefs,
    });
    await tabs.expectSelected('day');

    await tabs.select('week');
    expect(onSelectionChange).toHaveBeenCalledTimes(1);
    expect(onSelectionChange).toHaveBeenCalledWith('week');
    await tabs.expectSelected('day');

    await locator.getByTestId('parent-select-month').click();
    await tabs.expectSelected('month');
  });

  test('TB7: many tabs scroll horizontally inside the tablist and keep the focused tab in view', async () => {
    const manyState = tabsCatalog.states.find((s) => s.id === 'many');
    if (!manyState) {
      throw new Error('Missing many state in Tabs.catalog.tsx');
    }

    const { locator } = await renderWithProviders(<PageFixture>{manyState.render()}</PageFixture>);

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: manyTabDefs,
    });
    await tabs.expectAccessible();
    await tabs.expectSelected('day');

    await userEvent.tab();
    await tabs.expectTabFocused('day');

    await userEvent.keyboard('{End}');
    await tabs.expectTabFocused('statistics');
    await tabs.expectSelected('statistics');
    await tabs.expectTabInView('statistics');

    await expectNoAxeViolations();
    await screenshot();
  });
});
