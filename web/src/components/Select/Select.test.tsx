import { useState, type ComponentProps } from 'react';
import { Form } from 'react-aria-components';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Select, type SelectItem } from './Select';
import { SelectObject } from './Select.po';

type FormSubmitEvent = Parameters<NonNullable<ComponentProps<typeof Form>['onSubmit']>>[0];

function rangeItems(): ReadonlyArray<SelectItem> {
  return [
    { id: '1h', label: en('catalog.sample.selectRangeHours', { count: 1 }) },
    { id: '3h', label: en('catalog.sample.selectRangeHours', { count: 3 }) },
    { id: '6h', label: en('catalog.sample.selectRangeHours', { count: 6 }) },
    { id: '12h', label: en('catalog.sample.selectRangeHours', { count: 12 }) },
    { id: '24h', label: en('catalog.sample.selectRangeHours', { count: 24 }) },
  ];
}

function longRangeItems(): ReadonlyArray<SelectItem> {
  return [
    { id: '1h', label: en('catalog.sample.selectRangeHours', { count: 1 }) },
    { id: '3h', label: en('catalog.sample.selectRangeHours', { count: 3 }) },
    { id: '6h', label: en('catalog.sample.selectRangeHours', { count: 6 }) },
    { id: '12h', label: en('catalog.sample.selectRangeHours', { count: 12 }) },
    { id: 'long', label: en('catalog.sample.selectLongOption') },
  ];
}

function ControlledSelect({
  label,
  items,
  onChange,
}: {
  label: string;
  items: ReadonlyArray<SelectItem>;
  onChange: (id: string | null) => void;
}) {
  const [value] = useState<string | null>('6h');
  return <Select label={label} items={items} value={value} onChange={onChange} />;
}

describe('Select', () => {
  test('placeholder: renders closed trigger named with placeholder and label', async () => {
    const label = en('catalog.sample.selectLabel');
    const placeholder = en('select.placeholder');
    const { container, locator } = await renderWithProviders(
      <Select label={label} items={rangeItems()} />,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${placeholder} ${label}`,
      expanded: false,
      disabled: false,
    });
    await select.expectClosed();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('selected: shows selected option in trigger name and submits its id', async () => {
    const label = en('catalog.sample.selectLabel');
    const selectedLabel = en('catalog.sample.selectRangeHours', { count: 6 });
    const submitted: Array<[string, FormDataEntryValue]> = [];
    const onSubmit = (event: FormSubmitEvent) => {
      event.preventDefault();
      submitted.push(...new FormData(event.currentTarget).entries());
    };
    const { container, locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <Select name="chartRange" label={label} items={rangeItems()} defaultValue="6h" />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${selectedLabel} ${label}`,
      expanded: false,
      disabled: false,
    });
    await expectNoAxeViolations(container);
    await screenshot();

    await ButtonObject.find(locator, { name: en('catalog.sample.save') }).press();
    expect(submitted).toEqual([['chartRange', '6h']]);
  });

  test('with-description: links description to trigger without changing accessible name', async () => {
    const label = en('catalog.sample.selectLabel');
    const selectedLabel = en('catalog.sample.selectRangeHours', { count: 6 });
    const description = en('catalog.sample.selectDescription');
    const { container, locator } = await renderWithProviders(
      <Select label={label} description={description} items={rangeItems()} defaultValue="6h" />,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${selectedLabel} ${label}`,
      description,
      expanded: false,
    });
    await select.expectDescription(description);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled: ignores clicks, Tab skips it and onChange is not called', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.selectLabel');
    const selectedLabel = en('catalog.sample.selectRangeHours', { count: 6 });
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('catalog.sample.close')}</Button>
        <Select
          label={label}
          items={rangeItems()}
          defaultValue="6h"
          isDisabled
          onChange={onChange}
        />
      </div>,
    );

    const before = ButtonObject.find(locator, {
      testId: 'before-button',
      name: en('catalog.sample.close'),
    });
    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${selectedLabel} ${label}`,
      expanded: false,
      disabled: true,
    });

    await select.pressIgnoringState();
    await select.expectClosed();
    expect(onChange).not.toHaveBeenCalled();

    await before.press();
    await userEvent.tab();
    await select.expectNotFocused();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled-option: marks option disabled, ignores forced click and arrows skip it', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.selectLabel');
    const items: ReadonlyArray<SelectItem> = [
      { id: '1h', label: en('catalog.sample.selectRangeHours', { count: 1 }) },
      { id: '3h', label: en('catalog.sample.selectRangeHours', { count: 3 }), isDisabled: true },
      { id: '6h', label: en('catalog.sample.selectRangeHours', { count: 6 }) },
      { id: '12h', label: en('catalog.sample.selectRangeHours', { count: 12 }) },
      { id: '24h', label: en('catalog.sample.selectRangeHours', { count: 24 }) },
    ];
    const { container, locator } = await renderWithProviders(
      <Select label={label} items={items} defaultValue="1h" onChange={onChange} />,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 1 })} ${label}`,
      expanded: false,
    });
    await expectNoAxeViolations(container);
    await screenshot();

    await select.open();
    await select.expectOpen(label);
    await select.expectOptionAccessible('3h', {
      name: en('catalog.sample.selectRangeHours', { count: 3 }),
      disabled: true,
      selected: false,
    });
    await expectNoAxeViolations(container);
    await screenshot();

    await select.pressOptionIgnoringState('3h');
    expect(onChange).not.toHaveBeenCalled();
    await select.expectOptionAccessible('1h', { selected: true });

    await select.pressKey('{ArrowDown}');
    await select.expectOptionFocused('6h');
    await select.pressKey('{Enter}');
    expect(onChange).toHaveBeenCalledWith('6h');
  });

  test('required-invalid: includes required word in name, blocks submit, focuses trigger and clears on choose', async () => {
    const onSubmit = vi.fn((event: FormSubmitEvent) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.selectLabel');
    const placeholder = en('select.placeholder');
    const requiredWord = en('field.requiredMark');
    const errorText = en('field.error.requiredSelect');
    const { container, locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <Select name="chartRange" label={label} items={rangeItems()} isRequired />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${placeholder} ${label} ${requiredWord}`,
      expanded: false,
    });

    await ButtonObject.find(locator, { name: en('catalog.sample.save') }).press();
    expect(onSubmit).not.toHaveBeenCalled();
    await select.expectFocused();
    await select.expectAccessible({
      name: `${placeholder} ${label} ${requiredWord}`,
      description: errorText,
      expanded: false,
    });
    await select.expectError(errorText);
    await expectNoAxeViolations(container);
    await screenshot();

    await select.open();
    await select.choose('6h');
    await select.expectClosed();
    await select.expectError(null);
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 6 })} ${label} ${requiredWord}`,
      expanded: false,
    });
  });

  test('server-error: shows message from Form validationErrors and clears on change', async () => {
    const label = en('catalog.sample.selectLabel');
    const serverError = en('catalog.sample.selectServerError');
    const { container, locator } = await renderWithProviders(
      <Form validationErrors={{ chartRange: serverError }}>
        <Select name="chartRange" label={label} items={rangeItems()} defaultValue="6h" />
      </Form>,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 6 })} ${label}`,
      description: serverError,
      expanded: false,
    });
    await select.expectError(serverError);
    await expectNoAxeViolations(container);
    await screenshot();

    await select.open();
    await select.choose('12h');
    await select.expectError(null);
  });

  test('long-option: wraps full option text in trigger without horizontal overflow', async () => {
    const label = en('catalog.sample.selectLabel');
    const longLabel = en('catalog.sample.selectLongOption');
    const { container, locator } = await renderWithProviders(
      <Select label={label} items={longRangeItems()} defaultValue="long" />,
    );

    const select = SelectObject.find(locator, { label });
    await select.expectAccessible({
      name: `${longLabel} ${label}`,
      expanded: false,
    });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('keyboard-focused-option: moves focus to 6 hours without selecting it while 3 hours stays selected', async () => {
    const label = en('catalog.sample.selectLabel');
    const { locator } = await renderWithProviders(
      <Select label={label} items={rangeItems()} defaultValue="3h" />,
    );

    const select = SelectObject.find(locator, { label });
    await select.focusWithKeyboard();
    await select.pressKey('{ArrowDown}');
    await select.expectOpen(label);
    await select.pressKey('{ArrowDown}');
    await select.expectOptionFocused('6h');
    await select.expectOptionAccessible('6h', {
      name: en('catalog.sample.selectRangeHours', { count: 6 }),
      selected: false,
    });
    await select.expectOptionAccessible('3h', {
      name: en('catalog.sample.selectRangeHours', { count: 3 }),
      selected: true,
    });
    await expectNoAxeViolations();
    await screenshot();
  });

  test('open: opens listbox named by label with selected option marked', async () => {
    const label = en('catalog.sample.selectLabel');
    const { container, locator } = await renderWithProviders(
      <Select label={label} items={rangeItems()} defaultValue="6h" />,
    );

    const select = SelectObject.find(locator, { label });
    await select.open();
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 6 })} ${label}`,
      expanded: true,
    });
    await select.expectOpen(label);
    await select.expectOptionAccessible('6h', {
      name: en('catalog.sample.selectRangeHours', { count: 6 }),
      selected: true,
    });
    await select.expectOptionAccessible('1h', {
      name: en('catalog.sample.selectRangeHours', { count: 1 }),
      selected: false,
    });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('open-long-option: wraps long option in open listbox without horizontal overflow', async () => {
    const label = en('catalog.sample.selectLabel');
    const longLabel = en('catalog.sample.selectLongOption');
    const { container, locator } = await renderWithProviders(
      <Select label={label} items={longRangeItems()} defaultValue="long" />,
    );

    const select = SelectObject.find(locator, { label });
    await select.open();
    await select.expectOpen(label);
    await select.expectOptionAccessible('long', { name: longLabel, selected: true });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('click flow: choosing by id updates value, calls onChange once, closes and restores focus', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.selectLabel');
    const { locator } = await renderWithProviders(
      <Select label={label} items={rangeItems()} onChange={onChange} />,
    );

    const select = SelectObject.find(locator, { label });
    await select.open();
    await select.choose('12h');

    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith('12h');
    await select.expectClosed();
    await select.expectFocused();
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 12 })} ${label}`,
      expanded: false,
    });
  });

  test('keyboard: Tab focuses, ArrowDown opens, arrows move focus, Enter selects and Escape cancels', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.selectLabel');
    const { locator } = await renderWithProviders(
      <Select label={label} items={rangeItems()} defaultValue="3h" onChange={onChange} />,
    );

    const select = SelectObject.find(locator, { label });
    await select.focusWithKeyboard();

    await select.pressKey('{ArrowDown}');
    await select.expectOpen(label);
    await select.pressKey('{ArrowDown}');
    await select.expectOptionFocused('6h');
    await select.pressKey('{Enter}');
    await select.expectClosed();
    await select.expectFocused();
    expect(onChange).toHaveBeenLastCalledWith('6h');

    await select.pressKey('{Enter}');
    await select.expectOpen(label);
    await select.pressKey('{ArrowDown}');
    await select.pressKey('{Escape}');
    await select.expectClosed();
    await select.expectFocused();
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 6 })} ${label}`,
      expanded: false,
    });

    await select.pressKey(' ');
    await select.expectOpen(label);
    await select.pressKey('{Escape}');
    await select.expectClosed();
  });

  test('closed-trigger keys: ArrowRight, ArrowLeft and typeahead change selection', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.selectLabel');
    const items: ReadonlyArray<SelectItem> = [
      { id: 'alpha', label: en('catalog.sample.radioGroupOptionDefault') },
      { id: 'soft', label: en('catalog.sample.radioGroupOptionSoft') },
      { id: 'off', label: en('catalog.sample.radioGroupOptionOff') },
    ];
    const { locator } = await renderWithProviders(
      <Select label={label} items={items} defaultValue="alpha" onChange={onChange} />,
    );

    const select = SelectObject.find(locator, { label });
    await select.focusWithKeyboard();

    await select.pressKey('{ArrowRight}');
    expect(onChange).toHaveBeenLastCalledWith('soft');
    await select.expectAccessible({
      name: `${en('catalog.sample.radioGroupOptionSoft')} ${label}`,
      expanded: false,
    });

    await select.pressKey('{ArrowLeft}');
    expect(onChange).toHaveBeenLastCalledWith('alpha');
    await select.expectAccessible({
      name: `${en('catalog.sample.radioGroupOptionDefault')} ${label}`,
      expanded: false,
    });

    await select.pressKey('o');
    expect(onChange).toHaveBeenLastCalledWith('off');
    await select.expectAccessible({
      name: `${en('catalog.sample.radioGroupOptionOff')} ${label}`,
      expanded: false,
    });
  });

  test('controlled: keeps parent value when onChange does not update state', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.selectLabel');
    const { locator } = await renderWithProviders(
      <ControlledSelect label={label} items={rangeItems()} onChange={onChange} />,
    );

    const select = SelectObject.find(locator, { label });
    await select.open();
    await select.choose('24h');
    expect(onChange).toHaveBeenCalledWith('24h');
    await select.expectAccessible({
      name: `${en('catalog.sample.selectRangeHours', { count: 6 })} ${label}`,
      expanded: false,
    });
  });

  test('form data: unselected submits empty string, selected submits id and disabled is omitted', async () => {
    const submitted: Array<[string, FormDataEntryValue]> = [];
    const onSubmit = (event: FormSubmitEvent) => {
      event.preventDefault();
      submitted.push(...new FormData(event.currentTarget).entries());
    };
    const label = en('catalog.sample.selectLabel');
    const { locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <Select data-testid="empty-select" name="emptyRange" label={label} items={rangeItems()} />
        <Select
          data-testid="chosen-select"
          name="chosenRange"
          label={label}
          items={rangeItems()}
          defaultValue="12h"
        />
        <Select
          data-testid="disabled-select"
          name="disabledRange"
          label={label}
          items={rangeItems()}
          defaultValue="6h"
          isDisabled
        />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    await ButtonObject.find(locator, { name: en('catalog.sample.save') }).press();
    expect(submitted).toEqual([
      ['emptyRange', ''],
      ['chosenRange', '12h'],
    ]);
  });

  test('finds two instances with custom data-testid and isolated portal ids', async () => {
    const firstLabel = en('catalog.sample.selectLabel');
    const secondLabel = en('catalog.sample.radioGroupLabel');
    const secondItems: ReadonlyArray<SelectItem> = [
      { id: 'default', label: en('catalog.sample.radioGroupOptionDefault') },
      { id: 'soft', label: en('catalog.sample.radioGroupOptionSoft') },
      { id: 'off', label: en('catalog.sample.radioGroupOptionOff') },
    ];
    const { locator } = await renderWithProviders(
      <div>
        <Select
          data-testid="range-select"
          label={firstLabel}
          items={rangeItems()}
          defaultValue="3h"
        />
        <Select
          data-testid="alarm-select"
          label={secondLabel}
          items={secondItems}
          defaultValue="soft"
        />
      </div>,
    );

    const first = SelectObject.find(locator, { testId: 'range-select', label: firstLabel });
    const second = SelectObject.find(locator, { testId: 'alarm-select', label: secondLabel });

    await first.open();
    await first.expectOpen(firstLabel);
    await first.expectOptionAccessible('3h', { selected: true });
    await first.pressKey('{Escape}');

    await second.open();
    await second.expectOpen(secondLabel);
    await second.expectOptionAccessible('soft', { selected: true });
  });
});
