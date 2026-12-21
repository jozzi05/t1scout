import type { ComponentProps } from 'react';
import { Form } from 'react-aria-components';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Checkbox } from './Checkbox';
import { CheckboxObject } from './Checkbox.po';

type FormSubmitEvent = Parameters<NonNullable<ComponentProps<typeof Form>['onSubmit']>>[0];

describe('Checkbox', () => {
  test('unchecked: renders unchecked enabled checkbox with label as accessible name', async () => {
    const label = en('catalog.sample.checkboxLabel');
    const { container, locator } = await renderWithProviders(<Checkbox label={label} />);

    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label });
    await checkbox.expectSelected(false);
    await checkbox.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('checked: renders checked enabled checkbox', async () => {
    const label = en('catalog.sample.checkboxLabel');
    const { container, locator } = await renderWithProviders(
      <Checkbox label={label} defaultSelected />,
    );

    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label });
    await checkbox.expectSelected(true);
    await checkbox.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled: ignores clicks and Tab skips it', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.checkboxLabel');
    const { container, locator } = await renderWithProviders(
      <div>
        <button type="button" data-testid="before-button">
          {en('catalog.sample.close')}
        </button>
        <Checkbox label={label} isDisabled onChange={onChange} />
      </div>,
    );

    const before = locator.getByTestId('before-button');
    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label });
    await checkbox.expectSelected(false);
    await checkbox.expectDisabled();

    await checkbox.pressIgnoringState();
    await checkbox.expectSelected(false);
    expect(onChange).not.toHaveBeenCalled();

    await before.click();
    await userEvent.tab();
    await checkbox.expectNotFocused();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled-checked: stays checked, ignores clicks and Tab skips it', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.checkboxLabel');
    const { container, locator } = await renderWithProviders(
      <div>
        <button type="button" data-testid="before-button">
          {en('catalog.sample.close')}
        </button>
        <Checkbox label={label} isDisabled defaultSelected onChange={onChange} />
      </div>,
    );

    const before = locator.getByTestId('before-button');
    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label });
    await checkbox.expectSelected(true);
    await checkbox.expectDisabled();

    await checkbox.pressIgnoringState();
    await checkbox.expectSelected(true);
    expect(onChange).not.toHaveBeenCalled();

    await before.click();
    await userEvent.tab();
    await checkbox.expectNotFocused();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-description: links description without adding it to accessible name', async () => {
    const label = en('catalog.sample.checkboxLabel');
    const description = en('catalog.sample.checkboxDescription');
    const { container, locator } = await renderWithProviders(
      <Checkbox label={label} description={description} />,
    );

    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label, description });
    await checkbox.expectDescription(description);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('long-label: wraps long label without clipping and keeps full accessible name', async () => {
    const label = en('catalog.sample.checkboxLongLabel');
    const { container, locator } = await renderWithProviders(<Checkbox label={label} />);

    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label });
    await checkbox.expectSelected(false);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('required-invalid: blocks submit when unchecked, shows error and clears on toggle', async () => {
    const onSubmit = vi.fn((event: FormSubmitEvent) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.checkboxRequiredLabel');
    const errorText = en('field.error.requiredCheckbox');
    const { container, locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <Checkbox label={label} name="rememberDevice" isRequired />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    const checkbox = CheckboxObject.find(locator);
    const submit = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await submit.press();

    expect(onSubmit).not.toHaveBeenCalled();
    await checkbox.expectAccessible({ name: label, description: errorText });
    await checkbox.expectInvalid(true);
    await checkbox.expectError(errorText);
    await expectNoAxeViolations(container);
    await screenshot();

    await checkbox.toggle();
    await checkbox.expectSelected(true);
    await checkbox.expectInvalid(false);
    await checkbox.expectError(null);
  });

  test('server-error: shows error message from Form validationErrors', async () => {
    const label = en('catalog.sample.checkboxRequiredLabel');
    const serverError = en('catalog.sample.checkboxServerError');
    const { container, locator } = await renderWithProviders(
      <Form validationErrors={{ rememberDevice: serverError }}>
        <Checkbox name="rememberDevice" label={label} />
      </Form>,
    );

    const checkbox = CheckboxObject.find(locator);
    await checkbox.expectAccessible({ name: label, description: serverError });
    await checkbox.expectInvalid(true);
    await checkbox.expectError(serverError);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('label click toggles state and calls onChange with true then false', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.checkboxLabel');
    const { locator } = await renderWithProviders(<Checkbox label={label} onChange={onChange} />);

    const checkbox = CheckboxObject.find(locator);
    await checkbox.toggle();
    await checkbox.expectSelected(true);
    expect(onChange).toHaveBeenNthCalledWith(1, true);

    await checkbox.toggle();
    await checkbox.expectSelected(false);
    expect(onChange).toHaveBeenNthCalledWith(2, false);
  });

  test('keyboard: Tab focuses, Space toggles, Enter does not toggle and submits Form', async () => {
    const onSubmit = vi.fn((event: FormSubmitEvent) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.checkboxLabel');
    const { container, locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <Checkbox label={label} name="includeTreatments" />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    const checkbox = CheckboxObject.find(locator);
    await checkbox.focusWithKeyboard();
    await expectNoAxeViolations(container);
    await screenshot();

    await checkbox.pressKey(' ');
    await checkbox.expectSelected(true);

    await checkbox.pressKey('{Enter}');
    await checkbox.expectSelected(true);
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });

  test('controlled: stays unchecked when parent does not update isSelected', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.checkboxLabel');
    const { locator } = await renderWithProviders(
      <Checkbox label={label} isSelected={false} onChange={onChange} />,
    );

    const checkbox = CheckboxObject.find(locator);
    await checkbox.toggle();
    expect(onChange).toHaveBeenCalledWith(true);
    await checkbox.expectSelected(false);
  });

  test('form data: checked submits name=value and unchecked omits name', async () => {
    const submitted: Array<[string, FormDataEntryValue]> = [];
    const onSubmit = (event: FormSubmitEvent) => {
      event.preventDefault();
      submitted.push(...new FormData(event.currentTarget).entries());
    };
    const { locator } = await renderWithProviders(
      <Form onSubmit={onSubmit}>
        <Checkbox
          data-testid="checked-box"
          name="includeTreatments"
          value="yes"
          defaultSelected
          label={en('catalog.sample.checkboxLabel')}
        />
        <Checkbox
          data-testid="unchecked-box"
          name="rememberDevice"
          value="yes"
          label={en('catalog.sample.checkboxRequiredLabel')}
        />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    await ButtonObject.find(locator, { name: en('catalog.sample.save') }).press();

    expect(submitted).toEqual([['includeTreatments', 'yes']]);
  });

  test('finds default and custom data-testid instances on the same screen', async () => {
    const firstLabel = en('catalog.sample.checkboxLabel');
    const secondLabel = en('catalog.sample.checkboxRequiredLabel');
    const { locator } = await renderWithProviders(
      <div>
        <Checkbox label={firstLabel} />
        <Checkbox data-testid="remember-checkbox" label={secondLabel} />
      </div>,
    );

    const first = CheckboxObject.find(locator);
    const second = CheckboxObject.find(locator, { testId: 'remember-checkbox' });

    await first.expectAccessible({ name: firstLabel });
    await second.expectAccessible({ name: secondLabel });
  });
});
