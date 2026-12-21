import { describe, expect, onTestFinished, test, vi } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { TextField } from '../TextField/TextField';
import { Form, type FormProps } from './Form';
import { FormObject, observeFormSubmits } from './Form.po';

function createDeferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('Form', () => {
  test('default: renders form with enabled submit accessibly', async () => {
    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const { container, locator } = await renderWithProviders(
      <Form aria-label={formLabel} onSubmit={() => {}}>
        <TextField label={fieldLabel} />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );
    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    const submit = form.submitButton({ name: saveLabel });

    await form.expectAccessible();
    await field.expectAccessible();
    await submit.expectAccessible();
    await submit.expectEnabled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('pending: renders form with pending submit accessibly', async () => {
    const formLabel = en('catalog.sample.formPendingLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const { container, locator } = await renderWithProviders(
      <Form aria-label={formLabel} isPending onSubmit={() => {}}>
        <TextField label={fieldLabel} />
        <Button type="submit" isPending>
          {saveLabel}
        </Button>
      </Form>,
    );
    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    const submit = form.submitButton({ name: saveLabel });

    await form.expectAccessible();
    await field.expectAccessible();
    await submit.expectAccessible();
    await submit.expectPending();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('drops Enter submit while pending and keeps field value and focus', async () => {
    const onSubmit = vi.fn();
    const probe = observeFormSubmits();
    onTestFinished(() => {
      probe.dispose();
    });

    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <Form aria-label={formLabel} isPending onSubmit={onSubmit}>
        <TextField name="displayName" label={fieldLabel} />
        <Button type="submit" isPending>
          {saveLabel}
        </Button>
      </Form>,
    );

    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    const submit = form.submitButton({ name: saveLabel });

    await field.type('Alex');
    await field.commit();

    expect(onSubmit).not.toHaveBeenCalled();
    expect(probe.defaultPrevented).toEqual([true]);
    await field.expectValue('Alex');
    await field.expectFocused();
    await submit.expectPending();
  });

  test('submits once on Enter and once on button click when not pending', async () => {
    const seenDefaultPrevented: boolean[] = [];
    const onSubmit = vi.fn((event: Parameters<FormProps['onSubmit']>[0]) => {
      seenDefaultPrevented.push(event.defaultPrevented);
    });
    const probe = observeFormSubmits();
    onTestFinished(() => {
      probe.dispose();
    });

    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <Form aria-label={formLabel} onSubmit={onSubmit}>
        <TextField name="displayName" label={fieldLabel} />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );

    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    const submit = form.submitButton({ name: saveLabel });

    await field.commit();
    expect(onSubmit).toHaveBeenCalledTimes(1);
    expect(seenDefaultPrevented).toEqual([true]);
    expect(probe.defaultPrevented).toEqual([true]);

    await submit.press();
    expect(onSubmit).toHaveBeenCalledTimes(2);
    expect(seenDefaultPrevented).toEqual([true, true]);
    expect(probe.defaultPrevented).toEqual([true, true]);
  });

  test('submits once on Enter after leaving pending state', async () => {
    const onSubmit = vi.fn();
    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const screen = await renderWithProviders(
      <Form aria-label={formLabel} isPending onSubmit={onSubmit}>
        <TextField name="displayName" label={fieldLabel} />
        <Button type="submit" isPending>
          {saveLabel}
        </Button>
      </Form>,
    );

    const form = FormObject.find(screen.locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    await field.commit();
    expect(onSubmit).not.toHaveBeenCalled();

    await screen.rerender(
      <Form aria-label={formLabel} onSubmit={onSubmit}>
        <TextField name="displayName" label={fieldLabel} />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );

    await field.commit();
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });

  test('locks repeated submits while returned promise is pending and releases on resolve', async () => {
    const first = createDeferred<undefined>();
    const onSubmit = vi.fn(() => first.promise);
    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <Form aria-label={formLabel} onSubmit={onSubmit}>
        <TextField name="displayName" label={fieldLabel} />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );

    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    const submit = form.submitButton({ name: saveLabel });

    await field.commit();
    await field.commit();
    await submit.press();
    expect(onSubmit).toHaveBeenCalledTimes(1);

    first.resolve(undefined);
    await first.promise;
    // Allow microtasks from Form's release handler to settle.
    await Promise.resolve();

    await field.commit();
    expect(onSubmit).toHaveBeenCalledTimes(2);
  });

  test('releases in-flight lock when returned promise rejects', async () => {
    const first = createDeferred<undefined>();
    const onSubmit = vi
      .fn<() => Promise<undefined>>()
      .mockImplementationOnce(() => first.promise)
      .mockResolvedValueOnce(undefined);
    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldLabel');
    const saveLabel = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <Form aria-label={formLabel} onSubmit={onSubmit}>
        <TextField name="displayName" label={fieldLabel} />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );

    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });

    await field.commit();
    await field.commit();
    expect(onSubmit).toHaveBeenCalledTimes(1);

    first.reject(new Error('save failed'));
    await first.promise.catch(() => undefined);

    await field.commit();
    expect(onSubmit).toHaveBeenCalledTimes(2);
  });

  test('blocks submit with native required validation and shows translated error', async () => {
    const onSubmit = vi.fn();
    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldRequiredLabel');
    const saveLabel = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <Form aria-label={formLabel} onSubmit={onSubmit}>
        <TextField name="email" label={fieldLabel} isRequired />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );

    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    await field.commit();

    expect(onSubmit).not.toHaveBeenCalled();
    await field.expectInvalid(true);
    await field.expectError(en('field.error.required'));
  });

  test('passes validationErrors to the matching TextField', async () => {
    const serverError = en('catalog.sample.textFieldError');
    const formLabel = en('catalog.sample.formLabel');
    const fieldLabel = en('catalog.sample.textFieldRequiredLabel');
    const { container, locator } = await renderWithProviders(
      <Form aria-label={formLabel} validationErrors={{ email: serverError }} onSubmit={() => {}}>
        <TextField name="email" label={fieldLabel} />
        <Button type="submit">{en('catalog.sample.save')}</Button>
      </Form>,
    );

    const form = FormObject.find(locator, { name: formLabel });
    const field = form.field({ label: fieldLabel });
    await form.expectAccessible();
    await field.expectInvalid(true);
    await field.expectError(serverError);
    await expectNoAxeViolations(container);
  });

  test('unnamed form is verified through its submit button', async () => {
    const saveLabel = en('catalog.sample.save');
    const { locator } = await renderWithProviders(
      <Form onSubmit={() => {}}>
        <TextField name="displayName" label={en('catalog.sample.textFieldLabel')} />
        <Button type="submit">{saveLabel}</Button>
      </Form>,
    );

    const form = FormObject.find(locator, { submitLabel: saveLabel });
    await form.expectAccessible();
  });
});
