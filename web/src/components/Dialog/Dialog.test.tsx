import type { ReactNode } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';

import { expectHiddenFromAssistiveTech, expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Heading } from '../Heading/Heading';
import { Text } from '../Text/Text';
import { Dialog, DialogTrigger } from './Dialog';
import { DialogObject } from './Dialog.po';

function PageFixture({ children }: { children: ReactNode }) {
  return (
    <main>
      <Heading level={1}>{en('catalog.title')}</Heading>
      {children}
    </main>
  );
}

describe('Dialog', () => {
  test('default: starts closed with accessible trigger, opens accessibly', async () => {
    const title = en('catalog.sample.dialogTitle');
    const triggerLabel = en('catalog.sample.dialogOpen');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="dialog-default-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );
    const trigger = ButtonObject.find(locator, {
      testId: 'dialog-default-trigger',
      name: triggerLabel,
    });
    const dialog = DialogObject.find(page, { title });

    await trigger.expectAccessible();
    await dialog.expectClosed();

    await trigger.press();
    await dialog.expectOpen();
    await expectNoAxeViolations();
    await screenshot();
  });

  test('description: starts closed with accessible trigger, opens accessibly', async () => {
    const title = en('catalog.sample.dialogTitle');
    const description = en('catalog.sample.dialogDescription');
    const triggerLabel = en('catalog.sample.dialogWithDescription');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="dialog-description-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            description={description}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );
    const trigger = ButtonObject.find(locator, {
      testId: 'dialog-description-trigger',
      name: triggerLabel,
    });
    const dialog = DialogObject.find(page, { title, description });

    await trigger.expectAccessible();
    await dialog.expectClosed();

    await trigger.press();
    await dialog.expectOpen();
    await expectNoAxeViolations();
    await screenshot();
  });

  test('dismissable: starts closed with accessible trigger, opens accessibly', async () => {
    const title = en('catalog.sample.dialogTitle');
    const triggerLabel = en('catalog.sample.dialogDismissable');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="dialog-dismissable-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            isDismissable
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );
    const trigger = ButtonObject.find(locator, {
      testId: 'dialog-dismissable-trigger',
      name: triggerLabel,
    });
    const dialog = DialogObject.find(page, { title });

    await trigger.expectAccessible();
    await dialog.expectClosed();

    await trigger.press();
    await dialog.expectOpen();
    await expectNoAxeViolations();
    await screenshot();
  });

  test('D2: opens by press and by Enter with title as h2 and optional description', async () => {
    const title = en('catalog.sample.dialogTitle');
    const description = en('catalog.sample.dialogDescription');
    const triggerLabel = en('catalog.sample.dialogOpen');

    const { locator, rerender } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, { testId: 'open-trigger', name: triggerLabel });
    const dialogNoDesc = DialogObject.find(page, { title });

    await trigger.press();
    await dialogNoDesc.expectOpen();
    await expectNoAxeViolations();
    await dialogNoDesc.pressEscape();
    await dialogNoDesc.expectClosed();

    await rerender(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            description={description}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    await trigger.expectFocused();
    await userEvent.keyboard('{Enter}');
    const dialogWithDesc = DialogObject.find(page, { title, description });
    await dialogWithDesc.expectOpen();
    await expectNoAxeViolations();
    await screenshot();
  });

  test('D3: focuses dialog on open and traps Tab / Shift+Tab inside', async () => {
    const title = en('catalog.sample.dialogTitle');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.dialogOpen')}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <>
                <Button variant="secondary" data-testid="action-first" onPress={close}>
                  {en('catalog.sample.close')}
                </Button>
                <Button variant="primary" data-testid="action-last" onPress={close}>
                  {en('catalog.sample.save')}
                </Button>
              </>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.dialogOpen'),
    });
    const dialog = DialogObject.find(page, { title });
    const firstAction = dialog.action('action-first', en('catalog.sample.close'));
    const lastAction = dialog.action('action-last', en('catalog.sample.save'));

    await trigger.press();
    await dialog.expectOpen();
    await dialog.expectFocused();

    await userEvent.tab();
    await firstAction.expectFocused();

    await userEvent.tab();
    await lastAction.expectFocused();

    await userEvent.tab();
    await firstAction.expectFocused();

    await userEvent.tab({ shift: true });
    await lastAction.expectFocused();
  });

  test('D4: hides trigger from assistive technology while open', async () => {
    const title = en('catalog.sample.dialogTitle');
    const triggerLabel = en('catalog.sample.dialogOpen');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, { testId: 'open-trigger', name: triggerLabel });
    const dialog = DialogObject.find(page, { title });

    await trigger.press();
    await dialog.expectOpen();
    await expectHiddenFromAssistiveTech(locator.getByTestId('open-trigger'));
  });

  test('D5: Escape closes and returns focus to trigger', async () => {
    const title = en('catalog.sample.dialogTitle');
    const triggerLabel = en('catalog.sample.dialogOpen');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, { testId: 'open-trigger', name: triggerLabel });
    const dialog = DialogObject.find(page, { title });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.pressEscape();
    await dialog.expectClosed();
    await trigger.expectFocused();
  });

  test('D6: action calling close closes dialog and returns focus to trigger', async () => {
    const title = en('catalog.sample.dialogTitle');
    const triggerLabel = en('catalog.sample.dialogOpen');
    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, { testId: 'open-trigger', name: triggerLabel });
    const dialog = DialogObject.find(page, { title });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.action('dialog-close', en('catalog.sample.close')).press();
    await dialog.expectClosed();
    await trigger.expectFocused();
  });

  test('D7: outside press does not close by default, closes when isDismissable', async () => {
    const title = en('catalog.sample.dialogTitle');
    const triggerLabel = en('catalog.sample.dialogOpen');
    const { locator, rerender } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, { testId: 'open-trigger', name: triggerLabel });
    const dialog = DialogObject.find(page, { title });

    await trigger.press();
    await dialog.expectOpen();
    await dialog.pressOutside();
    await dialog.expectOpen();

    await dialog.pressEscape();
    await dialog.expectClosed();

    await rerender(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{triggerLabel}</Button>
          <Dialog
            title={title}
            isDismissable
            actions={({ close }) => (
              <Button variant="secondary" data-testid="dialog-close" onPress={close}>
                {en('catalog.sample.close')}
              </Button>
            )}
          >
            <Text>{en('catalog.sample.dialogBody')}</Text>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    await trigger.press();
    await dialog.expectOpen();
    await dialog.pressOutside();
    await dialog.expectClosed();
    await trigger.expectFocused();
  });

  test('D8: controlled isOpen opens, Escape calls onOpenChange(false) once, isOpen={false} closes', async () => {
    const onOpenChange = vi.fn();
    const title = en('catalog.sample.dialogTitle');
    const { rerender } = await renderWithProviders(
      <PageFixture>
        <Dialog
          title={title}
          isOpen
          onOpenChange={onOpenChange}
          actions={({ close }) => (
            <Button variant="secondary" data-testid="dialog-close" onPress={close}>
              {en('catalog.sample.close')}
            </Button>
          )}
        >
          <Text>{en('catalog.sample.dialogBody')}</Text>
        </Dialog>
      </PageFixture>,
    );

    const dialog = DialogObject.find(page, { title });
    await dialog.expectOpen();
    await dialog.pressEscape();
    expect(onOpenChange).toHaveBeenCalledTimes(1);
    expect(onOpenChange).toHaveBeenCalledWith(false);

    await rerender(
      <PageFixture>
        <Dialog
          title={title}
          isOpen={false}
          onOpenChange={onOpenChange}
          actions={({ close }) => (
            <Button variant="secondary" data-testid="dialog-close" onPress={close}>
              {en('catalog.sample.close')}
            </Button>
          )}
        >
          <Text>{en('catalog.sample.dialogBody')}</Text>
        </Dialog>
      </PageFixture>,
    );
    await dialog.expectClosed();
  });

  test('D9: long body scrolls via overlay without clipping title and keeps last action reachable', async () => {
    const title = en('catalog.sample.dialogTitle');
    const paragraph = en('catalog.sample.dialogBody');
    const paragraphs = Array.from({ length: 18 }, (_, i) => i);

    const { locator } = await renderWithProviders(
      <PageFixture>
        <DialogTrigger>
          <Button data-testid="open-trigger">{en('catalog.sample.dialogOpen')}</Button>
          <Dialog
            title={title}
            description={en('catalog.sample.dialogDescription')}
            actions={({ close }) => (
              <>
                <Button variant="secondary" data-testid="action-first" onPress={close}>
                  {en('catalog.sample.close')}
                </Button>
                <Button variant="primary" data-testid="action-last" onPress={close}>
                  {en('catalog.sample.save')}
                </Button>
              </>
            )}
          >
            <div className="flex flex-col gap-3">
              {paragraphs.map((key) => (
                <Text key={key}>{paragraph}</Text>
              ))}
            </div>
          </Dialog>
        </DialogTrigger>
      </PageFixture>,
    );

    const trigger = ButtonObject.find(locator, {
      testId: 'open-trigger',
      name: en('catalog.sample.dialogOpen'),
    });
    const dialog = DialogObject.find(page, {
      title,
      description: en('catalog.sample.dialogDescription'),
    });
    const lastAction = dialog.action('action-last', en('catalog.sample.save'));

    await trigger.press();
    await dialog.expectOpen();
    await expectNoAxeViolations();
    await dialog.scrollToTop();
    await dialog.expectTitleReachable();
    await dialog.expectNoHorizontalOverflow();

    await userEvent.tab();
    await userEvent.tab();
    await lastAction.expectFocused();
    await lastAction.expectInViewport();
    await dialog.expectNoHorizontalOverflow();
    await expectNoAxeViolations();
    await screenshot();
  });
});
