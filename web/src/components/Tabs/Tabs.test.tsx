import { useState } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Tabs, type TabItem } from './Tabs';
import { TabsObject, type TabDefinition } from './Tabs.po';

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

function defaultTabItems(): TabItem[] {
  return [
    {
      id: 'day',
      title: en('catalog.sample.tabDay'),
      content: <p>{en('catalog.sample.tabDayBody')}</p>,
    },
    {
      id: 'week',
      title: en('catalog.sample.tabWeek'),
      content: <p>{en('catalog.sample.tabWeekBody')}</p>,
    },
    {
      id: 'month',
      title: en('catalog.sample.tabMonth'),
      content: <p>{en('catalog.sample.tabMonthBody')}</p>,
    },
  ];
}

function manyTabItems(): TabItem[] {
  return [
    {
      id: 'day',
      title: en('catalog.sample.tabDay'),
      content: <p>{en('catalog.sample.tabDayBody')}</p>,
    },
    {
      id: 'week',
      title: en('catalog.sample.tabWeek'),
      content: <p>{en('catalog.sample.tabWeekBody')}</p>,
    },
    {
      id: 'month',
      title: en('catalog.sample.tabMonth'),
      content: <p>{en('catalog.sample.tabMonthBody')}</p>,
    },
    {
      id: 'quarter',
      title: en('catalog.sample.tabQuarter'),
      content: <p>{en('catalog.sample.tabQuarterBody')}</p>,
    },
    {
      id: 'half-year',
      title: en('catalog.sample.tabHalfYear'),
      content: <p>{en('catalog.sample.tabHalfYearBody')}</p>,
    },
    {
      id: 'year',
      title: en('catalog.sample.tabYear'),
      content: <p>{en('catalog.sample.tabYearBody')}</p>,
    },
    {
      id: 'patterns',
      title: en('catalog.sample.tabPatterns'),
      content: <p>{en('catalog.sample.tabPatternsBody')}</p>,
    },
    {
      id: 'statistics',
      title: en('catalog.sample.tabStatistics'),
      content: <p>{en('catalog.sample.tabStatisticsBody')}</p>,
    },
  ];
}

function ControlledTabs({ onSelectionChange }: { onSelectionChange: (id: string) => void }) {
  const [selectedKey, setSelectedKey] = useState('day');

  return (
    <main>
      <h1>{en('catalog.title')}</h1>
      <Tabs
        label={en('catalog.sample.tabsLabel')}
        items={defaultTabItems()}
        selectedKey={selectedKey}
        onSelectionChange={onSelectionChange}
      />
      <Button
        data-testid="parent-select-month"
        onPress={() => {
          setSelectedKey('month');
        }}
      >
        {en('catalog.sample.tabMonth')}
      </Button>
    </main>
  );
}

describe('Tabs', () => {
  test('renders default state accessibly', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <h1>{en('catalog.title')}</h1>
        <Tabs label={en('catalog.sample.tabsLabel')} items={defaultTabItems()} />
      </main>,
    );

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: defaultTabDefs,
    });
    await tabs.expectAccessible();
    await tabs.expectSelected('day');
    await expectNoAxeViolations();
    await screenshot();
  });

  test('renders many tabs state accessibly', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <h1>{en('catalog.title')}</h1>
        <Tabs label={en('catalog.sample.tabsLabel')} items={manyTabItems()} />
      </main>,
    );

    const tabs = TabsObject.find(locator, {
      label: en('catalog.sample.tabsLabel'),
      tabs: manyTabDefs,
    });
    await tabs.expectAccessible();
    await tabs.expectSelected('day');
    await expectNoAxeViolations();
    await screenshot();
  });

  test('TB1: exposes tablist, tabs and selected panel with proper names and ARIA wiring', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <h1>{en('catalog.title')}</h1>
        <Tabs label={en('catalog.sample.tabsLabel')} items={defaultTabItems()} />
      </main>,
    );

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
      <main>
        <h1>{en('catalog.title')}</h1>
        <Tabs
          label={en('catalog.sample.tabsLabel')}
          items={defaultTabItems()}
          defaultSelectedKey="day"
          onSelectionChange={onSelectionChange}
        />
      </main>,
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
    const { locator } = await renderWithProviders(
      <main>
        <h1>{en('catalog.title')}</h1>
        <Tabs label={en('catalog.sample.tabsLabel')} items={defaultTabItems()} />
      </main>,
    );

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

    const parentSelectMonth = ButtonObject.find(locator, {
      testId: 'parent-select-month',
      name: en('catalog.sample.tabMonth'),
    });
    await parentSelectMonth.expectAccessible();
    await parentSelectMonth.press();
    await tabs.expectSelected('month');
  });

  test('TB7: many tabs scroll horizontally inside the tablist and keep the focused tab in view', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <h1>{en('catalog.title')}</h1>
        <Tabs label={en('catalog.sample.tabsLabel')} items={manyTabItems()} />
      </main>,
    );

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
