import type { SubmitEvent } from 'react';
import { Form } from 'react-aria-components';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { TextField } from './TextField';
import textFieldCatalog from './TextField.catalog';
import { TextFieldObject } from './TextField.po';

function catalogStateOptions(stateId: string): { label: string; isPassword?: boolean } {
  if (stateId === 'required-error') return { label: en('catalog.sample.textFieldRequiredLabel') };
  if (stateId === 'password') {
    return { label: en('catalog.sample.textFieldPasswordLabel'), isPassword: true };
  }
  return { label: en('catalog.sample.textFieldLabel') };
}

describe('TextField', () => {
  describe('catalog states', () => {
    for (const state of textFieldCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());
        const opts = catalogStateOptions(state.id);
        const field = TextFieldObject.find(locator, opts);

        await field.expectAccessible();
        if (state.id === 'with-description') {
          await field.expectDescription(en('catalog.sample.textFieldDescription'));
        } else if (state.id === 'required-error') {
          await field.expectRequired();
          await field.expectInvalid(true);
          await field.expectError(en('catalog.sample.textFieldError'));
        } else if (state.id === 'disabled') {
          await field.expectDisabled();
        } else if (state.id === 'read-only') {
          await field.expectReadOnly();
        }

        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('focus ring is visible on keyboard focus', async () => {
    const label = en('catalog.sample.textFieldLabel');
    const { container, locator } = await renderWithProviders(<TextField label={label} />);

    const field = TextFieldObject.find(locator, { label });
    await userEvent.tab();
    await field.expectFocused();
    await field.expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('has exact label as accessible name with and without required mark and links description', async () => {
    const label = en('catalog.sample.textFieldLabel');
    const description = en('catalog.sample.textFieldDescription');
    const screen = await renderWithProviders(<TextField label={label} description={description} />);

    const field = TextFieldObject.find(screen.locator, { label });
    await field.expectAccessible();
    await field.expectDescription(description);

    await screen.rerender(<TextField label={label} description={description} isRequired />);
    await field.expectAccessible();
    await field.expectRequired();
    await field.expectDescription(description);
  });

  test('required empty field blocks form submit, shows translated error and takes focus', async () => {
    const onSubmit = vi.fn((event: SubmitEvent<HTMLFormElement>) => {
      event.preventDefault();
    });
    const label = en('catalog.sample.textFieldRequiredLabel');
    const { container, locator } = await renderWithProviders(
      <form onSubmit={onSubmit}>
        <TextField label={label} isRequired />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </form>,
    );

    const field = TextFieldObject.find(locator, { label });
    const submit = ButtonObject.find(locator, { name: en('catalog.sample.save') });
    await field.expectRequired();

    await submit.press();

    expect(onSubmit).not.toHaveBeenCalled();
    await field.expectInvalid(true);
    await field.expectError(en('field.error.required'));
    await field.expectFocused();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('email shows translated typeMismatch error on blur and clears when corrected', async () => {
    const label = en('catalog.sample.textFieldRequiredLabel');
    const { locator } = await renderWithProviders(<TextField label={label} type="email" />);

    const field = TextFieldObject.find(locator, { label });
    await field.type('not-an-email');
    await field.blur();

    await field.expectInvalid(true);
    await field.expectError(en('field.error.typeMismatchEmail'));

    await field.fill('user@example.com');
    await field.blur();

    await field.expectInvalid(false);
    await field.expectError(null);
  });

  test('shows custom validate message, controlled errorMessage, function errorMessage, and overrides native error', async () => {
    const label = en('catalog.sample.textFieldLabel');
    const customError = en('catalog.sample.textFieldError');
    const screen = await renderWithProviders(
      <TextField label={label} validate={(value) => (value === 'bad' ? customError : null)} />,
    );

    const field = TextFieldObject.find(screen.locator, { label });
    await field.type('bad');
    await field.blur();
    await field.expectInvalid(true);
    await field.expectError(customError);

    await screen.rerender(<TextField label={label} isInvalid errorMessage={customError} />);
    await field.expectInvalid(true);
    await field.expectError(customError);

    await screen.rerender(
      <TextField
        label={label}
        isInvalid
        errorMessage={(validation) => (validation.isInvalid ? customError : '')}
      />,
    );
    await field.expectInvalid(true);
    await field.expectError(customError);

    const onSubmit = vi.fn((event: SubmitEvent<HTMLFormElement>) => {
      event.preventDefault();
    });
    await screen.rerender(
      <form onSubmit={onSubmit}>
        <TextField label={label} isRequired errorMessage={customError} />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </form>,
    );
    const submit = ButtonObject.find(screen.locator, { name: en('catalog.sample.save') });
    await submit.press();
    expect(onSubmit).not.toHaveBeenCalled();
    await field.expectInvalid(true);
    await field.expectError(customError);
  });

  test('shows server-side error from Form validationErrors', async () => {
    const label = en('catalog.sample.textFieldRequiredLabel');
    const serverError = en('catalog.sample.textFieldError');
    const { container, locator } = await renderWithProviders(
      <Form validationErrors={{ email: serverError }}>
        <TextField name="email" label={label} />
      </Form>,
    );

    const field = TextFieldObject.find(locator, { label });
    await field.expectInvalid(true);
    await field.expectError(serverError);
    await expectNoAxeViolations(container);
  });

  test('disabled field is not focusable by Tab or editable; read-only is focusable but not editable', async () => {
    const label = en('catalog.sample.textFieldLabel');
    const screen = await renderWithProviders(
      <div>
        <button type="button" data-testid="before-button">
          {en('catalog.sample.close')}
        </button>
        <TextField label={label} isDisabled defaultValue="Alex" />
      </div>,
    );

    const before = screen.locator.getByTestId('before-button');
    const field = TextFieldObject.find(screen.locator, { label });
    await field.expectDisabled();
    await before.click();
    await userEvent.tab();
    await field.expectNotFocused();
    await field.expectValue('Alex');

    await screen.rerender(
      <div>
        <button type="button" data-testid="before-button">
          {en('catalog.sample.close')}
        </button>
        <TextField label={label} isReadOnly defaultValue="Alex" />
      </div>,
    );

    await field.expectReadOnly();
    await before.click();
    await userEvent.tab();
    await field.expectFocused();
    await userEvent.keyboard('X');
    await field.expectValue('Alex');
  });

  test('password field exposes label and type="password"', async () => {
    const label = en('catalog.sample.textFieldPasswordLabel');
    const { locator } = await renderWithProviders(<TextField label={label} type="password" />);

    const field = TextFieldObject.find(locator, { label, isPassword: true });
    await field.expectAccessible();
  });

  test('finds two fields on one screen by test id', async () => {
    const firstLabel = en('catalog.sample.textFieldLabel');
    const secondLabel = en('catalog.sample.textFieldRequiredLabel');
    const { locator } = await renderWithProviders(
      <div>
        <TextField data-testid="display-name-field" label={firstLabel} />
        <TextField data-testid="email-field" label={secondLabel} type="email" />
      </div>,
    );

    const first = TextFieldObject.find(locator, {
      testId: 'display-name-field',
      label: firstLabel,
    });
    const second = TextFieldObject.find(locator, {
      testId: 'email-field',
      label: secondLabel,
    });

    await first.expectAccessible();
    await second.expectAccessible();
  });
});
