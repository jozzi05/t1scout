import { useState, type ComponentProps } from 'react';
import { Form } from 'react-aria-components';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { RadioGroup, type RadioOption } from './RadioGroup';
import { RadioGroupObject } from './RadioGroup.po';

type FormSubmitEvent = Parameters<NonNullable<ComponentProps<typeof Form>['onSubmit']>>[0];

function unitItems(): ReadonlyArray<RadioOption> {
  return [
    { id: 'mgdl', label: en('common.unit.mgdl') },
    { id: 'mmol', label: en('common.unit.mmol') },
  ];
}

function alarmItems(): ReadonlyArray<RadioOption> {
  return [
    { id: 'default', label: en('catalog.sample.radioGroupOptionDefault') },
    { id: 'soft', label: en('catalog.sample.radioGroupOptionSoft') },
    { id: 'off', label: en('catalog.sample.radioGroupOptionOff') },
  ];
}

function alarmItemsWithDescriptions(): ReadonlyArray<RadioOption> {
  return [
    {
      id: 'default',
      label: en('catalog.sample.radioGroupOptionDefault'),
      description: en('catalog.sample.radioGroupOptionDefaultDescription'),
    },
    {
      id: 'soft',
      label: en('catalog.sample.radioGroupOptionSoft'),
      description: en('catalog.sample.radioGroupOptionSoftDescription'),
    },
    {
      id: 'off',
      label: en('catalog.sample.radioGroupOptionOff'),
      description: en('catalog.sample.radioGroupOptionOffDescription'),
    },
  ];
}

function ControlledRadioGroup({
  label,
  items,
  onChange,
}: {
  label: string;
  items: ReadonlyArray<RadioOption>;
  onChange: (value: string) => void;
}) {
  const [value] = useState('default');
  return <RadioGroup label={label} items={items} value={value} onChange={onChange} />;
}

describe('RadioGroup', () => {
  test('unselected: renders vertical radiogroup with unchecked unit options', async () => {
    const label = en('catalog.sample.radioGroupUnitLabel');
    const { container, locator } = await renderWithProviders(
      <RadioGroup label={label} items={unitItems()} />,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, orientation: 'vertical' });
    await group.expectOptionAccessible('mgdl', { name: en('common.unit.mgdl'), checked: false });
    await group.expectOptionAccessible('mmol', { name: en('common.unit.mmol'), checked: false });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('selected: marks chosen radio checked and submits name=id', async () => {
    const label = en('catalog.sample.radioGroupLabel');
    const submitted: Array<[string, FormDataEntryValue]> = [];
    const onSubmit = (event: FormSubmitEvent) => {
      event.preventDefault();
      submitted.push(...new FormData(event.currentTarget).entries());
    };
    const { container, locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <RadioGroup name="alarmSound" label={label} items={alarmItems()} defaultValue="soft" />
        <Button type="submit">{en('common.action.save')}</Button>
      </Form>,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, orientation: 'vertical' });
    await group.expectOptionChecked('default', false);
    await group.expectOptionChecked('soft', true);
    await group.expectOptionChecked('off', false);
    await expectNoAxeViolations(container);
    await screenshot();

    await ButtonObject.find(locator, { name: en('common.action.save') }).press();
    expect(submitted).toEqual([['alarmSound', 'soft']]);
  });

  test('with-description: links group description to group and each radio', async () => {
    const label = en('catalog.sample.radioGroupLabel');
    const description = en('catalog.sample.radioGroupDescription');
    const { container, locator } = await renderWithProviders(
      <RadioGroup
        label={label}
        description={description}
        items={alarmItems()}
        defaultValue="default"
      />,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, description });
    await group.expectDescription(description);
    await group.expectOptionAccessible('default', {
      name: en('catalog.sample.radioGroupOptionDefault'),
      description,
    });
    await group.expectOptionAccessible('soft', {
      name: en('catalog.sample.radioGroupOptionSoft'),
      description,
    });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('option-descriptions: links each option description without adding it to the option name', async () => {
    const label = en('catalog.sample.radioGroupLabel');
    const { container, locator } = await renderWithProviders(
      <RadioGroup label={label} items={alarmItemsWithDescriptions()} defaultValue="default" />,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label });
    await group.expectOptionAccessible('default', {
      name: en('catalog.sample.radioGroupOptionDefault'),
      description: en('catalog.sample.radioGroupOptionDefaultDescription'),
      checked: true,
    });
    await group.expectOptionDescriptionText(
      'default',
      en('catalog.sample.radioGroupOptionDefaultDescription'),
    );
    await group.expectOptionAccessible('soft', {
      name: en('catalog.sample.radioGroupOptionSoft'),
      description: en('catalog.sample.radioGroupOptionSoftDescription'),
      checked: false,
    });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('horizontal: renders horizontal orientation and wraps without horizontal overflow', async () => {
    const label = en('catalog.sample.radioGroupLabel');
    const { container, locator } = await renderWithProviders(
      <RadioGroup
        label={label}
        orientation="horizontal"
        items={alarmItems()}
        defaultValue="default"
      />,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, orientation: 'horizontal' });
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled: disables all radios, Tab skips group and forced click does not select', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.radioGroupLabel');
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('common.action.close')}</Button>
        <RadioGroup
          label={label}
          items={alarmItems()}
          defaultValue="default"
          isDisabled
          onChange={onChange}
        />
      </div>,
    );

    const before = ButtonObject.find(locator, {
      testId: 'before-button',
      name: en('common.action.close'),
    });
    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, disabled: true });
    await group.expectOptionDisabled('default', true);
    await group.expectOptionDisabled('soft', true);
    await group.expectOptionDisabled('off', true);

    await group.pressIgnoringState('soft');
    await group.expectOptionChecked('default', true);
    expect(onChange).not.toHaveBeenCalled();

    await before.press();
    await userEvent.tab();
    await group.expectOptionNotFocused('default');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled-option: disables option, ignores forced click and arrows skip it', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.radioGroupLabel');
    const items: ReadonlyArray<RadioOption> = [
      { id: 'default', label: en('catalog.sample.radioGroupOptionDefault') },
      { id: 'soft', label: en('catalog.sample.radioGroupOptionSoft'), isDisabled: true },
      { id: 'off', label: en('catalog.sample.radioGroupOptionOff') },
    ];
    const { container, locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('common.action.close')}</Button>
        <RadioGroup label={label} items={items} defaultValue="default" onChange={onChange} />
      </div>,
    );

    const before = ButtonObject.find(locator, {
      testId: 'before-button',
      name: en('common.action.close'),
    });
    const group = RadioGroupObject.find(locator, { label });
    await group.expectOptionDisabled('soft', true);

    await before.press();
    await group.focusWithKeyboard();
    await group.expectOptionFocused('default');
    await group.pressKey('{ArrowDown}');
    await group.expectOptionFocused('off');
    await group.expectOptionChecked('off', true);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith('off');

    await group.pressIgnoringState('soft');
    await group.expectOptionChecked('off', true);
    expect(onChange).toHaveBeenCalledTimes(1);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('required-invalid: marks group required, blocks submit, links error to radios and clears on choose', async () => {
    const onSubmit = vi.fn((event: FormSubmitEvent) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.radioGroupLabel');
    const errorText = en('field.error.requiredRadio');
    const { container, locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <RadioGroup name="alarmSound" label={label} items={alarmItems()} isRequired />
        <Button type="submit">{en('common.action.save')}</Button>
      </Form>,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, required: true, invalid: false });

    await ButtonObject.find(locator, { name: en('common.action.save') }).press();
    expect(onSubmit).not.toHaveBeenCalled();
    await group.expectAccessible({ name: label, required: true, invalid: true });
    await group.expectError(errorText);
    await group.expectOptionAccessible('default', { description: errorText });
    await group.expectOptionAccessible('soft', { description: errorText });
    await expectNoAxeViolations(container);
    await screenshot();

    await group.choose('soft');
    await group.expectOptionChecked('soft', true);
    await group.expectAccessible({ name: label, required: true, invalid: false });
    await group.expectError(null);
  });

  test('server-error: shows message from Form validationErrors and clears on selection change', async () => {
    const label = en('catalog.sample.radioGroupLabel');
    const serverError = en('catalog.sample.radioGroupServerError');
    const { container, locator } = await renderWithProviders(
      <Form validationErrors={{ alarmSound: serverError }}>
        <RadioGroup name="alarmSound" label={label} items={alarmItems()} defaultValue="default" />
      </Form>,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.expectAccessible({ name: label, invalid: true, description: serverError });
    await group.expectError(serverError);
    await expectNoAxeViolations(container);
    await screenshot();

    await group.choose('off');
    await group.expectOptionChecked('off', true);
    await group.expectError(null);
  });

  test('click: clicking option selects it and calls onChange with its id', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.radioGroupLabel');
    const { locator } = await renderWithProviders(
      <RadioGroup label={label} items={alarmItems()} onChange={onChange} />,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.choose('soft');
    await group.expectOptionChecked('soft', true);
    expect(onChange).toHaveBeenCalledWith('soft');
  });

  test('keyboard: Tab enters selected radio, arrows wrap selection and second Tab leaves group', async () => {
    const label = en('catalog.sample.radioGroupLabel');
    const { locator } = await renderWithProviders(
      <div>
        <RadioGroup label={label} items={alarmItems()} defaultValue="soft" />
        <Button data-testid="after-button">{en('common.action.close')}</Button>
      </div>,
    );

    const group = RadioGroupObject.find(locator, { label });
    const after = ButtonObject.find(locator, {
      testId: 'after-button',
      name: en('common.action.close'),
    });

    await group.focusWithKeyboard();
    await group.expectOptionFocused('soft');

    await group.pressKey('{ArrowDown}');
    await group.expectOptionFocused('off');
    await group.expectOptionChecked('off', true);

    await group.pressKey('{ArrowRight}');
    await group.expectOptionFocused('default');
    await group.expectOptionChecked('default', true);

    await group.pressKey('{ArrowUp}');
    await group.expectOptionFocused('off');
    await group.expectOptionChecked('off', true);

    await group.pressKey('{ArrowLeft}');
    await group.expectOptionFocused('soft');
    await group.expectOptionChecked('soft', true);

    await userEvent.tab();
    await after.expectFocused();
  });

  test('keyboard: Tab enters on the first enabled radio when nothing is selected', async () => {
    const label = en('catalog.sample.radioGroupUnitLabel');
    const { locator } = await renderWithProviders(<RadioGroup label={label} items={unitItems()} />);

    const group = RadioGroupObject.find(locator, { label });
    await group.focusWithKeyboard();
    await group.expectOptionFocused('mgdl');
    await group.expectOptionChecked('mgdl', false);
    await group.expectOptionChecked('mmol', false);
  });

  test('controlled: keeps parent value when onChange does not update state', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.radioGroupLabel');
    const { locator } = await renderWithProviders(
      <ControlledRadioGroup label={label} items={alarmItems()} onChange={onChange} />,
    );

    const group = RadioGroupObject.find(locator, { label });
    await group.choose('off');
    expect(onChange).toHaveBeenCalledWith('off');
    await group.expectOptionChecked('default', true);
    await group.expectOptionChecked('off', false);
  });

  test('form data: unselected omits name and selected submits name=id', async () => {
    const submitted: Array<[string, FormDataEntryValue]> = [];
    const onSubmit = (event: FormSubmitEvent) => {
      event.preventDefault();
      submitted.push(...new FormData(event.currentTarget).entries());
    };
    const { locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <RadioGroup
          data-testid="unit-group"
          name="glucoseUnit"
          label={en('catalog.sample.radioGroupUnitLabel')}
          items={unitItems()}
        />
        <RadioGroup
          data-testid="alarm-group"
          name="alarmSound"
          label={en('catalog.sample.radioGroupLabel')}
          items={alarmItems()}
          defaultValue="off"
        />
        <Button type="submit">{en('common.action.save')}</Button>
      </Form>,
    );

    await ButtonObject.find(locator, { name: en('common.action.save') }).press();
    expect(submitted).toEqual([['alarmSound', 'off']]);
  });

  test('finds two instances with custom data-testid on the same screen', async () => {
    const unitLabel = en('catalog.sample.radioGroupUnitLabel');
    const alarmLabel = en('catalog.sample.radioGroupLabel');
    const { locator } = await renderWithProviders(
      <div>
        <RadioGroup data-testid="unit-group" label={unitLabel} items={unitItems()} />
        <RadioGroup
          data-testid="alarm-group"
          label={alarmLabel}
          items={alarmItems()}
          defaultValue="default"
        />
      </div>,
    );

    const units = RadioGroupObject.find(locator, { testId: 'unit-group', label: unitLabel });
    const alarms = RadioGroupObject.find(locator, { testId: 'alarm-group', label: alarmLabel });

    await units.expectAccessible({ name: unitLabel });
    await alarms.expectAccessible({ name: alarmLabel });
    await alarms.expectOptionChecked('default', true);
  });
});
