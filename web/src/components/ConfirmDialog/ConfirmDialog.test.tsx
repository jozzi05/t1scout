import type { ReactNode } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { DialogTrigger } from '../Dialog/Dialog';
import { ConfirmDialog } from './ConfirmDialog';
import confirmDialogCatalog from './ConfirmDialog.catalog';
import { ConfirmDialogObject } from './ConfirmDialog.po';

function PageFixture({ children }: { children: ReactNode }) {
  return (
    <main>
      <h1>{en('catalog.title')}</h1>
      {children}
    </main>
  );
}

const catalogStateMeta: Record<
  string,
  {
    triggerTestId: string;
    triggerKey: 'catalog.sample.confirmDefaultTrigger' | 'catalog.sample.confirmDangerTrigger';
    titleKey: 'catalog.sample.confirmDefaultTitle' | 'catalog.sample.confirmDangerTitle';
    messageKey: 'catalog.sample.confirmDefaultMessage' | 'catalog.sample.confirmDangerMessage';
    confirmKey: 'catalog.sample.confirmDefaultLabel' | 'catalog.sample.confirmDangerLabel';
  }
> = {
  default: {
    triggerTestId: 'confirm-default-trigger',
    triggerKey: 'catalog.sample.confirmDefaultTrigger',
    titleKey: 'catalog.sample.confirmDefaultTitle',
    messageKey: 'catalog.sample.confirmDefaultMessage',
    confirmKey: 'catalog.sample.confirmDefaultLabel',
  },
  danger: {
    triggerTestId: 'confirm-danger-trigger',
    triggerKey: 'catalog.sample.confirmDangerTrigger',
    titleKey: 'catalog.sample.confirmDangerTitle',
    messageKey: 'catalog.sample.confirmDangerMessage',
    confirmKey: 'catalog.sample.confirmDangerLabel',
  },
};

describe('ConfirmDialog', () => {
  describe('catalog states', () => {
    for (const state of confirmDialogCatalog.states) {
      test(`D1: ${state.id} starts closed with accessible trigger, opens accessibly`, async () => {
        const meta = catalogStateMeta[state.id];
        if (!meta) throw new Error(`Missing metadata for state "${state.id}"`);

        const { locator } = await renderWithProviders(<PageFixture>{state.render()}</PageFixture>);
        const trigger = ButtonObject.find(locator, {
          testId: meta.triggerTestId,
          name: en(meta.triggerKey),
        });
        const dialog = ConfirmDialogObject.find(page, {
          title: en(meta.titleKey),
          message: en(meta.messageKey),
          confirmLabel: en(meta.confirmKey),
        });

        await trigger.expectAccessible();
        await dialog.expectClosed();

        await trigger.press();
        await dialog.expectOpen();
        await expectNoAxeViolations();
        await screenshot();
      });
    }
  });

  test('C1: renders alertdialog role, title, message, confirmLabel and default/custom cancelLabel', async () => {
    const title = en('catalog.sample.confirmDefaultTitle');
    const message = en('catalog.sample.confirmDefaultMessage');
    const confirmLabel = en('catalog.sample.confirmDefaultLabel');
    const customCancelLabel = en('catalog.sample.close');
    const onConfirm = vi.fn();

    const { locator, rerender } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.confirmDefaultTrigger')}</Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            onConfirm={onConfirm}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.confirmDefaultTrigger'),
    });
    const dialogDefaultCancel = ConfirmDialogObject.find(page, {
      title,
      message,
      confirmLabel,
    });

    await trigger.press();
    await dialogDefaultCancel.expectOpen();
    await expectNoAxeViolations();
    await dialogDefaultCancel.pressEscape();
    await dialogDefaultCancel.expectClosed();

    await rerender(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.confirmDefaultTrigger')}</Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            cancelLabel={customCancelLabel}
            onConfirm={onConfirm}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const dialogCustomCancel = ConfirmDialogObject.find(page, {
      title,
      message,
      confirmLabel,
      cancelLabel: customCancelLabel,
    });

    await trigger.press();
    await dialogCustomCancel.expectOpen();
    await expectNoAxeViolations();
  });

  test('C2: focuses Cancel initially on open', async () => {
    const title = en('catalog.sample.confirmDangerTitle');
    const message = en('catalog.sample.confirmDangerMessage');
    const confirmLabel = en('catalog.sample.confirmDangerLabel');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.confirmDangerTrigger')}</Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            tone="danger"
            onConfirm={vi.fn()}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.confirmDangerTrigger'),
    });
    const dialog = ConfirmDialogObject.find(page, { title, message, confirmLabel });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.cancelButton.expectFocused();
  });

  test('C3: Cancel closes without calling onConfirm and returns focus to trigger', async () => {
    const onConfirm = vi.fn();
    const title = en('catalog.sample.confirmDangerTitle');
    const message = en('catalog.sample.confirmDangerMessage');
    const confirmLabel = en('catalog.sample.confirmDangerLabel');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.confirmDangerTrigger')}</Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            tone="danger"
            onConfirm={onConfirm}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.confirmDangerTrigger'),
    });
    const dialog = ConfirmDialogObject.find(page, { title, message, confirmLabel });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.cancel();
    await dialog.expectClosed();
    expect(onConfirm).not.toHaveBeenCalled();
    await trigger.expectFocused();
  });

  test('C4: Escape closes without calling onConfirm and returns focus to trigger', async () => {
    const onConfirm = vi.fn();
    const title = en('catalog.sample.confirmDangerTitle');
    const message = en('catalog.sample.confirmDangerMessage');
    const confirmLabel = en('catalog.sample.confirmDangerLabel');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.confirmDangerTrigger')}</Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            tone="danger"
            onConfirm={onConfirm}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.confirmDangerTrigger'),
    });
    const dialog = ConfirmDialogObject.find(page, { title, message, confirmLabel });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.pressEscape();
    await dialog.expectClosed();
    expect(onConfirm).not.toHaveBeenCalled();
    await trigger.expectFocused();
  });

  test('C5: Confirm (mouse and Enter) calls onConfirm once, closes and returns focus to trigger', async () => {
    const onConfirm = vi.fn();
    const title = en('catalog.sample.confirmDefaultTitle');
    const message = en('catalog.sample.confirmDefaultMessage');
    const confirmLabel = en('catalog.sample.confirmDefaultLabel');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.confirmDefaultTrigger')}</Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            onConfirm={onConfirm}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.confirmDefaultTrigger'),
    });
    const dialog = ConfirmDialogObject.find(page, { title, message, confirmLabel });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.confirm();
    await dialog.expectClosed();
    expect(onConfirm).toHaveBeenCalledTimes(1);
    await trigger.expectFocused();

    await userEvent.keyboard('{Enter}');
    await dialog.expectOpen();
    await userEvent.tab();
    await dialog.confirmButton.expectFocused();
    await userEvent.keyboard('{Enter}');
    await dialog.expectClosed();
    expect(onConfirm).toHaveBeenCalledTimes(2);
    await trigger.expectFocused();
  });

  test('C6: danger tone keeps accessible confirmLabel and passes axe', async () => {
    const onConfirm = vi.fn();
    const title = en('catalog.sample.confirmDangerTitle');
    const message = en('catalog.sample.confirmDangerMessage');
    const confirmLabel = en('catalog.sample.confirmDangerLabel');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button variant="danger" data-testid="open-trigger">
            {en('catalog.sample.confirmDangerTrigger')}
          </Button>
          <ConfirmDialog
            title={title}
            message={message}
            confirmLabel={confirmLabel}
            tone="danger"
            onConfirm={onConfirm}
          />
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.confirmDangerTrigger'),
    });
    const dialog = ConfirmDialogObject.find(page, { title, message, confirmLabel });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.confirmButton.expectName(confirmLabel);
    await expectNoAxeViolations();
    await screenshot();
  });
});
