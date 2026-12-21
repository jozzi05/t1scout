import type { ReactNode } from 'react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Disclosure, type DisclosureHeadingLevel } from './Disclosure';
import disclosureCatalog from './Disclosure.catalog';
import { DisclosureObject } from './Disclosure.po';

function PageFixture({
  children,
  withSubheading = true,
}: {
  children: ReactNode;
  withSubheading?: boolean;
}) {
  const { t } = useTranslation();
  return (
    <main>
      <h1>{t('catalog.title')}</h1>
      {withSubheading && <h2>{t('app.name')}</h2>}
      {children}
    </main>
  );
}

function SampleDisclosure({
  headingLevel,
  defaultExpanded,
  onExpandedChange,
}: {
  headingLevel?: DisclosureHeadingLevel;
  defaultExpanded?: boolean;
  onExpandedChange?: (isExpanded: boolean) => void;
}) {
  const { t } = useTranslation();
  return (
    <PageFixture withSubheading={headingLevel !== 2}>
      <Disclosure
        title={t('catalog.sample.disclosureTitle')}
        {...(headingLevel !== undefined ? { headingLevel } : {})}
        {...(defaultExpanded !== undefined ? { defaultExpanded } : {})}
        {...(onExpandedChange !== undefined ? { onExpandedChange } : {})}
      >
        <p>{t('catalog.sample.disclosureBody')}</p>
      </Disclosure>
    </PageFixture>
  );
}

function ControlledDisclosure({
  onExpandedChange,
}: {
  onExpandedChange: (isExpanded: boolean) => void;
}) {
  const { t } = useTranslation();
  const [isExpanded, setIsExpanded] = useState(false);

  return (
    <PageFixture>
      <Disclosure
        title={t('catalog.sample.disclosureTitle')}
        isExpanded={isExpanded}
        onExpandedChange={onExpandedChange}
      >
        <p>{t('catalog.sample.disclosureBody')}</p>
      </Disclosure>
      <button
        type="button"
        data-testid="parent-expand"
        onClick={() => {
          setIsExpanded((prev) => !prev);
        }}
      >
        {t('catalog.sample.save')}
      </button>
    </PageFixture>
  );
}

describe('Disclosure', () => {
  describe('catalog states', () => {
    for (const state of disclosureCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { locator } = await renderWithProviders(<PageFixture>{state.render()}</PageFixture>);

        const disclosure = DisclosureObject.find(locator, {
          title: en('catalog.sample.disclosureTitle'),
        });
        await disclosure.expectAccessible();
        if (state.id === 'expanded') {
          await disclosure.expectExpanded();
        } else {
          await disclosure.expectCollapsed();
        }
        await expectNoAxeViolations();
        await screenshot();
      });
    }
  });

  test('DS1: is collapsed by default with a level-3 heading trigger and hidden panel', async () => {
    const { locator } = await renderWithProviders(<SampleDisclosure />);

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
      <SampleDisclosure onExpandedChange={onExpandedChange} />,
    );

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectCollapsed();

    await disclosure.toggle();
    await disclosure.expectExpanded();
    await disclosure.expectPanelText(en('catalog.sample.disclosureBody'));
    expect(onExpandedChange).toHaveBeenLastCalledWith(true);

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
      <SampleDisclosure defaultExpanded />,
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

    await controlledLocator.getByTestId('parent-expand').click();
    await controlled.expectExpanded();
  });

  test('DS4: renders a level-2 heading when headingLevel={2}', async () => {
    const { locator } = await renderWithProviders(<SampleDisclosure headingLevel={2} />);

    const disclosure = DisclosureObject.find(locator, {
      title: en('catalog.sample.disclosureTitle'),
    });
    await disclosure.expectAccessible(2);
    await disclosure.expectCollapsed();
    await expectNoAxeViolations();
  });
});
