import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Switch } from './Switch';
import { SwitchObject } from './Switch.po';

describe('Switch', () => {
  test('off: renders unchecked enabled switch with label as accessible name', async () => {
    const label = en('catalog.sample.switchLabel');
    const { container, locator } = await renderWithProviders(<Switch label={label} />);

    const control = SwitchObject.find(locator);
    await control.expectAccessible({ name: label });
    await control.expectSelected(false);
    await control.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('on: renders checked enabled switch', async () => {
    const label = en('catalog.sample.switchLabel');
    const { container, locator } = await renderWithProviders(
      <Switch label={label} defaultSelected />,
    );

    const control = SwitchObject.find(locator);
    await control.expectAccessible({ name: label });
    await control.expectSelected(true);
    await control.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled: ignores clicks and Tab skips it', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.switchLabel');
    const { container, locator } = await renderWithProviders(
      <div>
        <button type="button" data-testid="before-button">
          {en('catalog.sample.close')}
        </button>
        <Switch label={label} isDisabled onChange={onChange} />
      </div>,
    );

    const before = locator.getByTestId('before-button');
    const control = SwitchObject.find(locator);
    await control.expectAccessible({ name: label });
    await control.expectSelected(false);
    await control.expectDisabled();

    await control.pressIgnoringState();
    await control.expectSelected(false);
    expect(onChange).not.toHaveBeenCalled();

    await before.click();
    await userEvent.tab();
    await control.expectNotFocused();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('on-disabled: stays on, ignores clicks and Tab skips it', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.switchLabel');
    const { container, locator } = await renderWithProviders(
      <div>
        <button type="button" data-testid="before-button">
          {en('catalog.sample.close')}
        </button>
        <Switch label={label} isDisabled defaultSelected onChange={onChange} />
      </div>,
    );

    const before = locator.getByTestId('before-button');
    const control = SwitchObject.find(locator);
    await control.expectAccessible({ name: label });
    await control.expectSelected(true);
    await control.expectDisabled();

    await control.pressIgnoringState();
    await control.expectSelected(true);
    expect(onChange).not.toHaveBeenCalled();

    await before.click();
    await userEvent.tab();
    await control.expectNotFocused();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('with-description: links description without adding it to accessible name', async () => {
    const label = en('catalog.sample.switchLabel');
    const description = en('catalog.sample.switchDescription');
    const { container, locator } = await renderWithProviders(
      <Switch label={label} description={description} />,
    );

    const control = SwitchObject.find(locator);
    await control.expectAccessible({ name: label, description });
    await control.expectDescription(description);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('long-label: wraps long label without clipping and keeps full accessible name', async () => {
    const label = en('catalog.sample.switchLongLabel');
    const { container, locator } = await renderWithProviders(<Switch label={label} />);

    const control = SwitchObject.find(locator);
    await control.expectAccessible({ name: label });
    await control.expectSelected(false);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('click toggles state and calls onChange with true then false', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.switchLabel');
    const { locator } = await renderWithProviders(<Switch label={label} onChange={onChange} />);

    const control = SwitchObject.find(locator);
    await control.toggle();
    await control.expectSelected(true);
    expect(onChange).toHaveBeenNthCalledWith(1, true);

    await control.toggle();
    await control.expectSelected(false);
    expect(onChange).toHaveBeenNthCalledWith(2, false);
  });

  test('keyboard: Tab focuses, Space toggles, Enter does not toggle', async () => {
    const label = en('catalog.sample.switchLabel');
    const { container, locator } = await renderWithProviders(<Switch label={label} />);

    const control = SwitchObject.find(locator);
    await control.focusWithKeyboard();
    await expectNoAxeViolations(container);
    await screenshot();

    await control.pressKey(' ');
    await control.expectSelected(true);

    await control.pressKey('{Enter}');
    await control.expectSelected(true);
  });

  test('controlled: stays on old value when parent does not update isSelected', async () => {
    const onChange = vi.fn();
    const label = en('catalog.sample.switchLabel');
    const { locator } = await renderWithProviders(
      <Switch label={label} isSelected={false} onChange={onChange} />,
    );

    const control = SwitchObject.find(locator);
    await control.toggle();
    expect(onChange).toHaveBeenCalledWith(true);
    await control.expectSelected(false);
  });

  test('finds default and custom data-testid instances on the same screen', async () => {
    const firstLabel = en('catalog.sample.switchLabel');
    const secondLabel = en('catalog.sample.switchLongLabel');
    const { locator } = await renderWithProviders(
      <div>
        <Switch label={firstLabel} />
        <Switch data-testid="alarm-switch" label={secondLabel} />
      </div>,
    );

    const first = SwitchObject.find(locator);
    const second = SwitchObject.find(locator, { testId: 'alarm-switch' });

    await first.expectAccessible({ name: firstLabel });
    await second.expectAccessible({ name: secondLabel });
  });
});
