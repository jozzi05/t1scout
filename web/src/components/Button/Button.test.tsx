import { createRef, type SubmitEvent } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from './Button';
import { ButtonObject } from './Button.po';

describe('Button', () => {
  test('primary: renders enabled primary button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button variant="primary">{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('secondary: renders enabled secondary button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button variant="secondary">{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('quiet: renders enabled quiet button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button variant="quiet">{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('quiet-on-tone: renders enabled quiet-on-tone button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button variant="quiet-on-tone">{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('danger: renders enabled danger button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button variant="danger">{en('catalog.sample.delete')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.delete') });
    await button.expectAccessible();
    await button.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('disabled: renders disabled button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button isDisabled>{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.expectDisabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('pending: renders pending button accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Button isPending>{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.expectPending();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('calls onPress once when clicked', async () => {
    const onPress = vi.fn();
    const { locator } = await renderWithProviders(
      <Button onPress={onPress}>{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectAccessible();
    await button.press();

    expect(onPress).toHaveBeenCalledTimes(1);
  });

  test('forwards ref to the button element so callers can move focus to it', async () => {
    const ref = createRef<HTMLButtonElement>();
    const { container, locator } = await renderWithProviders(
      <Button ref={ref}>{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectNotFocused();
    expect(ref.current).toBeInstanceOf(HTMLButtonElement);
    (ref.current as HTMLButtonElement).focus();
    await button.expectFocused();
    await expectNoAxeViolations(container);
  });

  test('focuses with Tab and activates with Enter and Space', async () => {
    const onPress = vi.fn();
    const { locator } = await renderWithProviders(
      <Button onPress={onPress}>{en('catalog.sample.save')}</Button>,
    );

    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await userEvent.tab();
    await button.expectFocused();

    await userEvent.keyboard('{Enter}');
    expect(onPress).toHaveBeenCalledTimes(1);

    await userEvent.keyboard(' ');
    expect(onPress).toHaveBeenCalledTimes(2);
  });

  test('is not focusable and does not fire onPress when disabled', async () => {
    const onPress = vi.fn();
    const { locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('catalog.sample.close')}</Button>
        <Button isDisabled onPress={onPress}>
          {en('catalog.sample.save')}
        </Button>
      </div>,
    );

    const before = locator.getByTestId('before-button');
    const button = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await button.expectDisabled();

    await before.click();
    await expect.element(before).toHaveFocus();
    await userEvent.tab();
    await button.expectNotFocused();

    await button.pressIgnoringState();
    expect(onPress).not.toHaveBeenCalled();
  });

  test('blocks press, Enter and Space while pending with text label', async () => {
    const onPress = vi.fn();
    const label = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('catalog.sample.close')}</Button>
        <Button isPending onPress={onPress}>
          {label}
        </Button>
      </div>,
    );

    const before = locator.getByTestId('before-button');
    const button = ButtonObject.find(locator, { name: label });
    await button.expectAccessible();
    await button.expectPending();

    await before.click();
    await userEvent.tab();
    await button.expectFocused();
    await userEvent.keyboard('{Enter}');
    await userEvent.keyboard(' ');
    expect(onPress).not.toHaveBeenCalled();

    await button.pressIgnoringState();
    expect(onPress).not.toHaveBeenCalled();
  });

  test('keeps focus when entering and leaving pending state', async () => {
    const onPress = vi.fn();
    const label = en('catalog.sample.save');
    const screen = await renderWithProviders(
      <div>
        <Button data-testid="before-button">{en('catalog.sample.close')}</Button>
        <Button onPress={onPress}>{label}</Button>
      </div>,
    );

    const before = screen.locator.getByTestId('before-button');
    const button = ButtonObject.find(screen.locator, { name: label });
    await before.click();
    await userEvent.tab();
    await button.expectFocused();

    await screen.rerender(
      <div>
        <Button data-testid="before-button">{en('catalog.sample.close')}</Button>
        <Button isPending onPress={onPress}>
          {label}
        </Button>
      </div>,
    );
    await button.expectFocused();
    await button.expectPending();

    await screen.rerender(
      <div>
        <Button data-testid="before-button">{en('catalog.sample.close')}</Button>
        <Button onPress={onPress}>{label}</Button>
      </div>,
    );
    await button.expectFocused();
    await button.expectNotPending();
    await button.expectName(label);

    await userEvent.keyboard('{Enter}');
    expect(onPress).toHaveBeenCalledTimes(1);
  });

  test('announces pending text alongside aria-label for icon-only buttons', async () => {
    const label = en('catalog.sample.close');
    const screen = await renderWithProviders(
      <Button aria-label={label}>
        <span aria-hidden="true">×</span>
      </Button>,
    );

    const button = ButtonObject.find(screen.locator, { name: label });
    await button.expectAccessible();
    await button.expectNotPending();

    await screen.rerender(
      <Button aria-label={label} isPending>
        <span aria-hidden="true">×</span>
      </Button>,
    );
    await button.expectAccessible();
    await button.expectPending();
  });

  test('submits a form once when type is submit and blocks submit when pending', async () => {
    const onSubmit = vi.fn((event: SubmitEvent<HTMLFormElement>) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.save');
    const screen = await renderWithProviders(
      // Two text fields avoid HTML implicit submission on Enter while the button is pending
      // (React Aria switches type="submit" to type="button", which does not guard a single-field form).
      <form onSubmit={onSubmit}>
        <input type="text" aria-label={en('catalog.sample.close')} data-testid="form-input" />
        <input type="text" aria-label={en('catalog.sample.delete')} data-testid="form-input-2" />
        <Button type="submit">{label}</Button>
      </form>,
    );

    const button = ButtonObject.find(screen.locator, { name: label });
    await button.press();
    expect(onSubmit).toHaveBeenCalledTimes(1);

    await screen.rerender(
      <form onSubmit={onSubmit}>
        <input type="text" aria-label={en('catalog.sample.close')} data-testid="form-input" />
        <input type="text" aria-label={en('catalog.sample.delete')} data-testid="form-input-2" />
        <Button type="submit" isPending>
          {label}
        </Button>
      </form>,
    );
    await button.expectPending();
    await button.pressIgnoringState();
    expect(onSubmit).toHaveBeenCalledTimes(1);

    await screen.locator.getByTestId('form-input').click();
    await userEvent.keyboard('{Enter}');
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });

  test('defaults to type="button" and does not submit a form', async () => {
    const onSubmit = vi.fn((event: SubmitEvent<HTMLFormElement>) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <form onSubmit={onSubmit}>
        <Button>{label}</Button>
      </form>,
    );

    const button = ButtonObject.find(locator, { name: label });
    await button.press();

    expect(onSubmit).not.toHaveBeenCalled();
  });

  test('supports data-testid override for multiple buttons in one container', async () => {
    const { locator } = await renderWithProviders(
      <div>
        <Button data-testid="save-button">{en('catalog.sample.save')}</Button>
        <Button data-testid="delete-button" variant="danger">
          {en('catalog.sample.delete')}
        </Button>
      </div>,
    );

    const saveButton = ButtonObject.find(locator, {
      testId: 'save-button',
      name: en('catalog.sample.save'),
    });
    const deleteButton = ButtonObject.find(locator, {
      testId: 'delete-button',
      name: en('catalog.sample.delete'),
    });

    await saveButton.expectAccessible();
    await deleteButton.expectAccessible();
  });
});
