import type { SubmitEvent } from 'react';
import { Form } from 'react-aria-components';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { NumberField } from './NumberField';
import { NumberFieldObject } from './NumberField.po';

describe('NumberField', () => {
  test('mgdl: renders mg/dL number field accessibly', async () => {
    const label = en('catalog.sample.numberFieldMgdlLabel');
    const unit = en('common.unit.mgdl');
    const { container, locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={1} defaultValue={70} />,
    );
    const field = NumberFieldObject.find(locator, { label, unit });

    await field.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('mmol: renders mmol/L number field accessibly', async () => {
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { container, locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={0.1} defaultValue={5.5} />,
    );
    const field = NumberFieldObject.find(locator, { label, unit });

    await field.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('insulin: renders insulin number field accessibly', async () => {
    const label = en('catalog.sample.numberFieldInsulinLabel');
    const unit = en('common.unit.insulin');
    const { container, locator } = await renderWithProviders(
      <NumberField
        label={label}
        unit={unit}
        minValue={0}
        maxValue={25}
        step={0.05}
        defaultValue={1.5}
      />,
    );
    const field = NumberFieldObject.find(locator, { label, unit });

    await field.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('carbs: renders carbs number field accessibly', async () => {
    const label = en('catalog.sample.numberFieldCarbsLabel');
    const unit = en('common.unit.carbs');
    const { container, locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={1} defaultValue={45} />,
    );
    const field = NumberFieldObject.find(locator, { label, unit });

    await field.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('out-of-range: renders invalid number field with translated error accessibly', async () => {
    const label = en('catalog.sample.numberFieldMgdlLabel');
    const unit = en('common.unit.mgdl');
    const errorMessage = en('field.error.rangeUnderflow', {
      min: en('field.valueWithUnit', { value: '40', unit }),
    });
    const { container, locator } = await renderWithProviders(
      <NumberField
        label={label}
        unit={unit}
        minValue={40}
        maxValue={400}
        step={1}
        defaultValue={30}
        isInvalid
        errorMessage={errorMessage}
      />,
    );
    const field = NumberFieldObject.find(locator, { label, unit });

    await field.expectAccessible();
    await field.expectInvalid(true);
    await field.expectError(errorMessage);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled: renders disabled number field accessibly', async () => {
    const label = en('catalog.sample.numberFieldMgdlLabel');
    const unit = en('common.unit.mgdl');
    const { container, locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={1} defaultValue={100} isDisabled />,
    );
    const field = NumberFieldObject.find(locator, { label, unit });

    await field.expectAccessible();
    await field.expectDisabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('focus ring is visible on keyboard focus', async () => {
    const label = en('catalog.sample.numberFieldMgdlLabel');
    const unit = en('common.unit.mgdl');
    const { container, locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={1} />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await userEvent.tab();
    await field.expectFocused();
    await field.expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('includes unit in accessible name when provided and omits it otherwise', async () => {
    const label = en('catalog.sample.numberFieldMgdlLabel');
    const unit = en('common.unit.mgdl');
    const screen = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} />,
    );

    const withUnit = NumberFieldObject.find(screen.locator, { label, unit });
    await withUnit.expectAccessible();

    await screen.rerender(<NumberField label={label} minValue={0} />);
    const withoutUnit = NumberFieldObject.find(screen.locator, { label });
    await withoutUnit.expectAccessible();
  });

  test('typing 5.5 with step 0.1 calls onChange with 5.5 and displays 5.5', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={0.1} onChange={onChange} />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.type('5.5');
    await field.blur();

    expect(onChange).toHaveBeenLastCalledWith(5.5);
    await field.expectValue('5.5');
  });

  test('typing 5,5 in en gives 5.5, never 55', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={0.1} onChange={onChange} />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.type('5,5');
    await field.blur();

    expect(onChange).toHaveBeenLastCalledWith(5.5);
    await field.expectValue('5.5');
  });

  test('ArrowUp/ArrowDown change by step, Home/End jump to min/max, wheel does not change value', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.numberFieldInsulinLabel');
    const unit = en('common.unit.insulin');
    const { locator } = await renderWithProviders(
      <NumberField
        label={label}
        unit={unit}
        minValue={0}
        maxValue={10}
        step={0.5}
        defaultValue={2}
        onChange={onChange}
      />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.focus();
    await field.press('{ArrowUp}');
    await field.expectValue('2.5');
    expect(onChange).toHaveBeenLastCalledWith(2.5);

    await field.press('{ArrowDown}');
    await field.expectValue('2');
    expect(onChange).toHaveBeenLastCalledWith(2);

    await field.press('{Home}');
    await field.expectValue('0');
    expect(onChange).toHaveBeenLastCalledWith(0);

    await field.press('{End}');
    await field.expectValue('10');
    expect(onChange).toHaveBeenLastCalledWith(10);

    const callCountBeforeWheel = onChange.mock.calls.length;
    await field.wheel(100);
    await field.wheel(-100);
    await field.expectValue('10');
    expect(onChange).toHaveBeenCalledTimes(callCountBeforeWheel);
  });

  test('rangeUnderflow, rangeOverflow and stepMismatch keep typed value and show translated errors', async () => {
    const onChange = vi.fn();
    const mmolLabel = en('catalog.sample.numberFieldMmolLabel');
    const mmolUnit = en('common.unit.mmol');
    const screen = await renderWithProviders(
      <NumberField
        key="mmol"
        label={mmolLabel}
        unit={mmolUnit}
        minValue={3.9}
        maxValue={10}
        step={0.1}
        onChange={onChange}
      />,
    );

    const field = NumberFieldObject.find(screen.locator, { label: mmolLabel, unit: mmolUnit });

    await field.type('2.5');
    await field.blur();
    await field.expectValue('2.5');
    await field.expectInvalid(true);
    await field.expectError(
      en('field.error.rangeUnderflow', {
        min: en('field.valueWithUnit', { value: '3.9', unit: mmolUnit }),
      }),
    );

    await field.fill('12');
    await field.blur();
    await field.expectValue('12');
    await field.expectInvalid(true);
    await field.expectError(
      en('field.error.rangeOverflow', {
        max: en('field.valueWithUnit', { value: '10', unit: mmolUnit }),
      }),
    );

    await field.fill('5.55');
    await field.blur();
    await field.expectValue('5.55');
    await field.expectInvalid(true);
    await field.expectError(
      en('field.error.stepMismatch', {
        step: en('field.valueWithUnit', { value: '0.1', unit: mmolUnit }),
      }),
    );
    expect(onChange).not.toHaveBeenCalledWith(5.6);

    await field.fill('5.5');
    await field.blur();
    await field.expectValue('5.5');
    await field.expectInvalid(false);
    await field.expectError(null);

    const carbsOnChange = vi.fn();
    const carbsLabel = en('catalog.sample.numberFieldCarbsLabel');
    const carbsUnit = en('common.unit.carbs');
    await screen.rerender(
      <NumberField
        key="carbs"
        label={carbsLabel}
        unit={carbsUnit}
        minValue={0}
        step={1}
        onChange={carbsOnChange}
      />,
    );
    const carbsField = NumberFieldObject.find(screen.locator, {
      label: carbsLabel,
      unit: carbsUnit,
    });
    await carbsField.type('12.5');
    await carbsField.blur();
    await carbsField.expectValue('12.5');
    await carbsField.expectInvalid(true);
    await carbsField.expectError(
      en('field.error.stepMismatch', {
        step: en('field.valueWithUnit', { value: '1', unit: carbsUnit }),
      }),
    );
    expect(carbsOnChange).not.toHaveBeenCalledWith(125);
  });

  test('shows server-side error from Form validationErrors', async () => {
    const label = en('catalog.sample.numberFieldInsulinLabel');
    const unit = en('common.unit.insulin');
    const serverError = en('catalog.sample.textFieldError');
    const { container, locator } = await renderWithProviders(
      <Form validationErrors={{ dose: serverError }}>
        <NumberField name="dose" label={label} unit={unit} minValue={0} step={0.1} />
      </Form>,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.expectInvalid(true);
    await field.expectError(serverError);
    await expectNoAxeViolations(container);
  });

  test('pasting 5,5 in en normalises to 5.5 and rejects ambiguous pastes', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const screen = await renderWithProviders(
      <NumberField
        key="normalise"
        label={label}
        unit={unit}
        minValue={0}
        step={0.1}
        onChange={onChange}
      />,
    );

    const field = NumberFieldObject.find(screen.locator, { label, unit });
    await field.paste('5,5');
    await field.blur();
    expect(onChange).toHaveBeenLastCalledWith(5.5);
    await field.expectValue('5.5');

    await field.fill('1.2');
    await field.selectAll();
    await field.paste('3,4');
    await field.blur();
    expect(onChange).toHaveBeenLastCalledWith(3.4);
    await field.expectValue('3.4');

    const ambiguousOnChange = vi.fn();
    await screen.rerender(
      <NumberField
        key="ambiguous"
        label={label}
        unit={unit}
        minValue={0}
        step={0.1}
        onChange={ambiguousOnChange}
      />,
    );
    const ambiguousField = NumberFieldObject.find(screen.locator, { label, unit });
    await ambiguousField.paste('1,2,3');
    await ambiguousField.blur();
    await ambiguousField.expectValue('');
    expect(ambiguousOnChange).not.toHaveBeenCalled();

    await ambiguousField.paste('1,2.3');
    await ambiguousField.blur();
    await ambiguousField.expectValue('');
    expect(ambiguousOnChange).not.toHaveBeenCalled();

    await ambiguousField.fill('1.2');
    await ambiguousField.paste(',5');
    await ambiguousField.blur();
    await ambiguousField.expectValue('1.2');
  });

  test('pasting " 5,5\\n" in en trims and normalises to 5.5', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={0.1} onChange={onChange} />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.paste(' 5,5\n');
    await field.expectValue('5.5');
    await field.blur();

    expect(onChange).toHaveBeenLastCalledWith(5.5);
    await field.expectValue('5.5');
  });

  test("pasting 5,5 in en calls the caller's onPaste once and still normalises to 5.5", async () => {
    const onChange = vi.fn();
    const onPaste = vi.fn();
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { locator } = await renderWithProviders(
      <NumberField
        label={label}
        unit={unit}
        minValue={0}
        step={0.1}
        onChange={onChange}
        onPaste={onPaste}
      />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.paste('5,5');
    await field.blur();

    expect(onPaste).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith(5.5);
    await field.expectValue('5.5');
  });

  test("pasting 5.5 in en (no normalisation) calls the caller's onPaste once", async () => {
    const onPaste = vi.fn();
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={0.1} onPaste={onPaste} />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.paste('5.5');
    await field.blur();

    expect(onPaste).toHaveBeenCalledTimes(1);
    await field.expectValue('5.5');
  });

  test('out-of-range value blocks form submit and focuses the field', async () => {
    const onSubmit = vi.fn((event: SubmitEvent<HTMLFormElement>) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.numberFieldMgdlLabel');
    const unit = en('common.unit.mgdl');
    const { locator } = await renderWithProviders(
      <form onSubmit={onSubmit}>
        <NumberField label={label} unit={unit} minValue={40} maxValue={400} step={1} />
        <Button type="submit">{en('common.action.save')}</Button>
      </form>,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    const submit = ButtonObject.find(locator, { name: en('common.action.save') });
    await field.type('20');
    await field.blur();
    await submit.press();

    expect(onSubmit).not.toHaveBeenCalled();
    await field.expectInvalid(true);
    await field.expectError(
      en('field.error.rangeUnderflow', {
        min: en('field.valueWithUnit', { value: '40', unit }),
      }),
    );
    await field.expectFocused();
  });

  test('rejects non-numeric characters and a second decimal separator', async () => {
    const label = en('catalog.sample.numberFieldMmolLabel');
    const unit = en('common.unit.mmol');
    const { locator } = await renderWithProviders(
      <NumberField label={label} unit={unit} minValue={0} step={0.1} />,
    );

    const field = NumberFieldObject.find(locator, { label, unit });
    await field.type('abc5.5.2,9x');
    await field.expectValue('5.529');
  });

  test('supports disabled, read-only, and finding two fields by test id', async () => {
    const firstLabel = en('catalog.sample.numberFieldMgdlLabel');
    const firstUnit = en('common.unit.mgdl');
    const secondLabel = en('catalog.sample.numberFieldMmolLabel');
    const secondUnit = en('common.unit.mmol');
    const screen = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('common.action.close')}</Button>
        <NumberField
          data-testid="low-field"
          label={firstLabel}
          unit={firstUnit}
          minValue={0}
          defaultValue={70}
          isDisabled
        />
        <NumberField
          data-testid="high-field"
          label={secondLabel}
          unit={secondUnit}
          minValue={0}
          defaultValue={10}
          isReadOnly
        />
      </div>,
    );

    const before = screen.locator.getByTestId('before-button');
    const lowField = NumberFieldObject.find(screen.locator, {
      testId: 'low-field',
      label: firstLabel,
      unit: firstUnit,
    });
    const highField = NumberFieldObject.find(screen.locator, {
      testId: 'high-field',
      label: secondLabel,
      unit: secondUnit,
    });

    await lowField.expectAccessible();
    await lowField.expectDisabled();
    await highField.expectAccessible();
    await highField.expectReadOnly();

    await before.click();
    await userEvent.tab();
    await lowField.expectNotFocused();
    await highField.expectFocused();
    await userEvent.keyboard('9');
    await highField.expectValue('10');
  });
});
