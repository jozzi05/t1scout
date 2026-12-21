import type { ReactNode } from 'react';
import { Tabs as AriaTabs, Tab, TabList, TabPanel, type Key } from 'react-aria-components';

export interface TabItem {
  /** Kebab-case identifier used as the key and in test ids (`<testId>-tab-<id>`). */
  id: string;
  /** Short tab label, translated by the caller. */
  title: string;
  /** Panel content rendered only while this tab is selected. */
  content: ReactNode;
}

export interface TabsProps {
  /** Accessible name of the tablist (`aria-label`), translated by the caller. */
  label: string;
  items: readonly TabItem[];
  selectedKey?: string;
  defaultSelectedKey?: string;
  onSelectionChange?: (id: string) => void;
  'data-testid'?: string;
}

const tabListClasses = 'flex overflow-x-auto whitespace-nowrap border-b border-border';

const tabClasses =
  'min-h-11 min-w-11 shrink-0 cursor-pointer px-4 pt-2 pb-2.75 text-base font-medium text-muted -outline-offset-2 data-hovered:text-on-surface data-selected:border-b-3 data-selected:border-primary data-selected:pb-2 data-selected:font-semibold data-selected:text-on-surface';

const tabPanelClasses = 'pt-4 text-base text-on-surface';

/**
 * Horizontal tabs built on React Aria `Tabs`, `TabList`, `Tab` and `TabPanel` and themed with
 * semantic tokens only. Inactive panels are unmounted, so keep state that must survive tab
 * switches in the parent component.
 */
export function Tabs({
  label,
  items,
  selectedKey,
  defaultSelectedKey,
  onSelectionChange,
  'data-testid': testId = 'tabs',
}: TabsProps) {
  const handleSelectionChange = onSelectionChange
    ? (key: Key) => {
        onSelectionChange(String(key));
      }
    : undefined;

  return (
    <AriaTabs
      data-testid={testId}
      orientation="horizontal"
      {...(selectedKey !== undefined ? { selectedKey } : {})}
      {...(defaultSelectedKey !== undefined ? { defaultSelectedKey } : {})}
      {...(handleSelectionChange !== undefined ? { onSelectionChange: handleSelectionChange } : {})}
    >
      <TabList aria-label={label} data-testid={`${testId}-list`} className={tabListClasses}>
        {items.map((item) => (
          <Tab
            key={item.id}
            id={item.id}
            data-testid={`${testId}-tab-${item.id}`}
            className={tabClasses}
          >
            {item.title}
          </Tab>
        ))}
      </TabList>
      {items.map((item) => (
        <TabPanel
          key={item.id}
          id={item.id}
          data-testid={`${testId}-panel-${item.id}`}
          className={tabPanelClasses}
        >
          {item.content}
        </TabPanel>
      ))}
    </AriaTabs>
  );
}
