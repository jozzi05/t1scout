import { useState } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Heading } from '../Heading/Heading';
import { Text } from '../Text/Text';
import { Disclosure } from './Disclosure';
import { DisclosureObject } from './Disclosure.po';

function ControlledDisclosure({
  onExpandedChange,
}: {
  onExpandedChange: (isExpanded: boolean) => void;
}) {
  const [isExpanded, setIsExpanded] = useState(false);

  return (
    <main>
      <Heading level={1}>{en('catalog.title')}</Heading>
      <Heading level={2}>{en('app.name')}</Heading>
      <Disclosure
        title={en('catalog.sample.disclosureTitle')}
        isExpanded={isExpanded}
        onExpandedChange={onExpandedChange}
      >
        <Text>{en('catalog.sample.disclosureBody')}</Text>
      </Disclosure>
      <Button
        data-testid="parent-expand"
        onPress={() => {
          setIsExpanded(!isExpanded);
        }}
      >
        {en('catalog.sample.save')}
      </Button>
    </main>
  );
}

describe('Disclosure', () => {
  test('renders collapsed state accessibly', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <Heading level={1}>{en('catalog.title')}</Heading>
        <Heading level={2}>{en('app.name')}</Heading>
        <Disclosure title={en('catalog.sample.disclosureTitle')}>
          <Text>{en('catalog.sample.disclosureBody')}</Text>
        </Disclosure>
      </main>,
    );

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectAccessible();
    await disclosure.expectCollapsed();
    await expectNoAxeViolations();
    await screenshot();
  });

  test('renders expanded state accessibly', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <Heading level={1}>{en('catalog.title')}</Heading>
        <Heading level={2}>{en('app.name')}</Heading>
        <Disclosure title={en('catalog.sample.disclosureTitle')} defaultExpanded>
          <Text>{en('catalog.sample.disclosureBody')}</Text>
        </Disclosure>
      </main>,
    );

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectAccessible();
    await disclosure.expectExpanded();
    await disclosure.expectPanelText(en('catalog.sample.disclosureBody'));
    await expectNoAxeViolations();
    await screenshot();
  });

  test('DS1: is collapsed by default with a level-3 heading trigger and hidden panel', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <Heading level={1}>{en('catalog.title')}</Heading>
        <Heading level={2}>{en('app.name')}</Heading>
        <Disclosure title={en('catalog.sample.disclosureTitle')}>
          <Text>{en('catalog.sample.disclosureBody')}</Text>
        </Disclosure>
      </main>,
    );

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectAccessible(3);
    await disclosure.expectCollapsed();
    await expectNoAxeViolations();
  });

  test('DS2: toggles with click, Enter and Space and calls onExpandedChange', async () => {
    const onExpandedChange = vi.fn();
    const { locator } = await renderWithProviders(
      <main>
        <Heading level={1}>{en('catalog.title')}</Heading>
        <Heading level={2}>{en('app.name')}</Heading>
        <Disclosure
          title={en('catalog.sample.disclosureTitle')}
          onExpandedChange={onExpandedChange}
        >
          <Text>{en('catalog.sample.disclosureBody')}</Text>
        </Disclosure>
      </main>,
    );

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectCollapsed();

    await disclosure.toggle();
    await disclosure.expectExpanded();
    await disclosure.expectPanelText(en('catalog.sample.disclosureBody'));
    expect(onExpandedChange).toHaveBeenLastCalledWith(true);

    await disclosure.expectTriggerFocused();
    await userEvent.keyboard('{Enter}');
    await disclosure.expectCollapsed();
    expect(onExpandedChange).toHaveBeenLastCalledWith(false);

    await userEvent.keyboard(' ');
    await disclosure.expectExpanded();
    expect(onExpandedChange).toHaveBeenLastCalledWith(true);
    expect(onExpandedChange).toHaveBeenCalledTimes(3);

    await expectNoAxeViolations();
  });

  test('DS3: supports defaultExpanded and controlled isExpanded', async () => {
    const { locator: uncontrolledLocator } = await renderWithProviders(
      <main>
        <Heading level={1}>{en('catalog.title')}</Heading>
        <Heading level={2}>{en('app.name')}</Heading>
        <Disclosure title={en('catalog.sample.disclosureTitle')} defaultExpanded>
          <Text>{en('catalog.sample.disclosureBody')}</Text>
        </Disclosure>
      </main>,
    );
    const uncontrolled = DisclosureObject.find(uncontrolledLocator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await uncontrolled.expectExpanded();

    const onExpandedChange = vi.fn();
    const { locator: controlledLocator } = await renderWithProviders(
      <ControlledDisclosure onExpandedChange={onExpandedChange} />,
    );
    const controlled = DisclosureObject.find(controlledLocator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await controlled.expectCollapsed();

    await controlled.toggle();
    expect(onExpandedChange).toHaveBeenCalledTimes(1);
    expect(onExpandedChange).toHaveBeenCalledWith(true);
    await controlled.expectCollapsed();

    const parentExpand = ButtonObject.find(controlledLocator, {
      testId: 'parent-expand',
      name: en('catalog.sample.save'),
    });
    await parentExpand.expectAccessible();
    await parentExpand.press();
    await controlled.expectExpanded();
  });

  test('DS4: renders a level-2 heading when headingLevel={2}', async () => {
    const { locator } = await renderWithProviders(
      <main>
        <Heading level={1}>{en('catalog.title')}</Heading>
        <Disclosure title={en('catalog.sample.disclosureTitle')} headingLevel={2}>
          <Text>{en('catalog.sample.disclosureBody')}</Text>
        </Disclosure>
      </main>,
    );

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectAccessible(2);
    await disclosure.expectCollapsed();
    await expectNoAxeViolations();
  });
});
