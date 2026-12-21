import { useEffect, useState, type ReactNode } from 'react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { page, userEvent } from 'vitest/browser';
import { render } from 'vitest-browser-react';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Dialog, DialogTrigger } from '../Dialog/Dialog';
import { DialogObject } from '../Dialog/Dialog.po';
import toastCatalog from './Toast.catalog';
import { ToastRegionObject } from './Toast.po';
import { useToast, type ToastApi, type ToastTone } from './useToast';

function PageFixture({ children }: { children: ReactNode }) {
  return (
    <main>
      <h1>{en('catalog.title')}</h1>
      {children}
    </main>
  );
}

function ToastHarness({ onReady }: { onReady: (api: ToastApi) => void }) {
  const api = useToast();
  useEffect(() => {
    onReady(api);
  }, [api, onReady]);
  return (
    <Button variant="secondary" data-testid="outside-focus">
      {en('catalog.sample.save')}
    </Button>
  );
}

function BareConsumer() {
  useToast();
  return null;
}

describe('Toast', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  test('T0: renders no region before the first show()', async () => {
    await renderWithProviders(
      <PageFixture>
        <ToastHarness onReady={vi.fn()} />
      </PageFixture>,
    );
    await ToastRegionObject.find(page).expectAbsent();
    await expectNoAxeViolations();
  });

  test('T1: shows each of the 4 tones in the named region with alertdialog name, description and alert content', async () => {
    const cases: Array<{ tone: ToastTone; title: string; description: string }> = [
      {
        tone: 'info',
        title: en('catalog.sample.toastInfoTitle'),
        description: en('catalog.sample.toastInfoDescription'),
      },
      {
        tone: 'success',
        title: en('catalog.sample.toastSuccessTitle'),
        description: en('catalog.sample.toastSuccessDescription'),
      },
      {
        tone: 'warning',
        title: en('catalog.sample.toastWarningTitle'),
        description: en('catalog.sample.toastWarningDescription'),
      },
      {
        tone: 'critical',
        title: en('catalog.sample.toastCriticalTitle'),
        description: en('catalog.sample.toastCriticalDescription'),
      },
    ];

    let api: ToastApi | undefined;
    await renderWithProviders(
      <PageFixture>
        <ToastHarness
          onReady={(ready) => {
            api = ready;
          }}
        />
      </PageFixture>,
    );

    for (const item of cases) {
      const key = api?.show(item);
      const region = ToastRegionObject.find(page);
      await region.expectAccessible();
      await region.expectCount(1);

      const toast = region.toast(0);
      await toast.expectAccessible();
      await toast.expectTone(item.tone);
      await toast.expectTitle(item.tone, item.title);
      await toast.expectDescription(item.description);

      await expectNoAxeViolations();
      await screenshot();

      if (key !== undefined) {
        api?.close(key);
      }
      await region.expectAbsent();
    }

    // No description case: accessible description is empty
    const noDescKey = api?.show({ tone: 'info', title: en('catalog.sample.toastInfoTitle') });
    const region = ToastRegionObject.find(page);
    await region.expectAccessible();
    await region.expectCount(1);
    const toast = region.toast(0);
    await toast.expectAccessible();
    await toast.expectTone('info');
    await toast.expectTitle('info', en('catalog.sample.toastInfoTitle'));
    await toast.expectNoDescription();
    await expectNoAxeViolations();
    await screenshot();

    if (noDescKey !== undefined) {
      api?.close(noDescKey);
    }
    await region.expectAbsent();
  });

  test('T2: info/success auto-close at 6000 ms, pause while focused and resume on blur; warning/critical stay after 10 min; no timers after unmount', async () => {
    vi.useFakeTimers();

    let api: ToastApi | undefined;
    const { unmount } = await renderWithProviders(
      <ToastHarness
        onReady={(ready) => {
          api = ready;
        }}
      />,
    );

    const region = ToastRegionObject.find(page);
    const outsideButton = ButtonObject.find(page, {
      testId: 'outside-focus',
      name: en('catalog.sample.save'),
    });

    // info: present at 5999 ms, gone at 6000 ms
    api?.show({ tone: 'info', title: en('catalog.sample.toastInfoTitle') });
    await region.expectCount(1);
    await vi.advanceTimersByTimeAsync(5999);
    await region.expectCount(1);
    await vi.advanceTimersByTimeAsync(1);
    await region.expectAbsent();

    // success: pause while focused with keyboard, resume after moving focus out
    api?.show({ tone: 'success', title: en('catalog.sample.toastSuccessTitle') });
    await region.expectCount(1);
    await region.toast(0).focus();
    await vi.advanceTimersByTimeAsync(60_000);
    await region.expectCount(1);

    await outsideButton.press();
    await outsideButton.expectFocused();
    await vi.advanceTimersByTimeAsync(6000);
    await region.expectAbsent();

    // warning and critical: register no timer and remain present after 10 min
    const timersBefore = vi.getTimerCount();
    const warningKey = api?.show({
      tone: 'warning',
      title: en('catalog.sample.toastWarningTitle'),
    });
    const criticalKey = api?.show({
      tone: 'critical',
      title: en('catalog.sample.toastCriticalTitle'),
    });
    expect(vi.getTimerCount()).toBe(timersBefore);
    await region.expectCount(2);
    await vi.advanceTimersByTimeAsync(600_000);
    await region.expectCount(2);
    if (warningKey !== undefined) {
      api?.close(warningKey);
    }
    if (criticalKey !== undefined) {
      api?.close(criticalKey);
    }

    // auto-closing toast cleared on unmount leaves no timers
    api?.show({ tone: 'info', title: en('catalog.sample.toastInfoTitle') });
    await region.expectCount(1);
    await unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  test('T3: close button closes on click, Enter and Space; F6 into region, Tab, Enter closes and returns focus to trigger (real timers)', async () => {
    const defaultState = toastCatalog.states[0];
    if (defaultState === undefined) {
      throw new Error('Toast catalog is missing its default state.');
    }
    await renderWithProviders(<PageFixture>{defaultState.render()}</PageFixture>);

    const region = ToastRegionObject.find(page);
    const infoTrigger = ButtonObject.find(page, {
      testId: 'toast-trigger-info',
      name: en('catalog.sample.toastInfoTrigger'),
    });
    const warningTrigger = ButtonObject.find(page, {
      testId: 'toast-trigger-warning',
      name: en('catalog.sample.toastWarningTrigger'),
    });

    // Click dismiss
    await warningTrigger.press();
    await region.expectCount(1);
    await region.toast(0).expectDismissName();
    await expectNoAxeViolations();
    await region.toast(0).dismiss();
    await region.expectAbsent();
    await expectNoAxeViolations();

    // Enter dismiss
    await warningTrigger.press();
    await region.expectCount(1);
    await expectNoAxeViolations();
    await region.toast(0).pressDismissKey('Enter');
    await region.expectAbsent();

    // Space dismiss
    await warningTrigger.press();
    await region.expectCount(1);
    await expectNoAxeViolations();
    await region.toast(0).pressDismissKey('Space');
    await region.expectAbsent();

    // F6 into region -> Tab to toast -> Tab to close -> Enter -> focus back on trigger
    await infoTrigger.press();
    await infoTrigger.expectFocused();
    await region.expectCount(1);
    await userEvent.keyboard('{F6}');
    await region.expectFocused();
    await userEvent.tab();
    await region.toast(0).expectFocused();
    await userEvent.tab();
    await region.toast(0).expectDismissFocused();
    await userEvent.keyboard('{Enter}');
    await region.expectAbsent();
    await infoTrigger.expectFocused();
    await expectNoAxeViolations();
  });

  test('T4: showing 4 toasts displays newest 3 and restores the first when one closes', async () => {
    let api: ToastApi | undefined;
    await renderWithProviders(
      <PageFixture>
        <ToastHarness
          onReady={(ready) => {
            api = ready;
          }}
        />
      </PageFixture>,
    );

    const t1 = en('catalog.sample.toastInfoTitle');
    const t2 = en('catalog.sample.toastSuccessTitle');
    const t3 = en('catalog.sample.toastWarningTitle');
    const t4 = en('catalog.sample.toastCriticalTitle');

    api?.show({ tone: 'warning', title: t1 });
    api?.show({ tone: 'warning', title: t2 });
    api?.show({ tone: 'warning', title: t3 });
    api?.show({ tone: 'warning', title: t4 });

    const region = ToastRegionObject.find(page);
    await region.expectCount(3);
    await region.expectContainsTitle(t4);
    await region.expectContainsTitle(t3);
    await region.expectContainsTitle(t2);
    await region.expectMissingTitle(t1);
    await expectNoAxeViolations();

    await region.dismissByTitle(t4);
    await region.expectCount(3);
    await region.expectContainsTitle(t1);
    await region.expectMissingTitle(t4);
    await expectNoAxeViolations();
  });

  test('T5: show() returns distinct keys and close(key) closes only that toast', async () => {
    let api: ToastApi | undefined;
    await renderWithProviders(
      <PageFixture>
        <ToastHarness
          onReady={(ready) => {
            api = ready;
          }}
        />
      </PageFixture>,
    );

    const keyA = api?.show({ tone: 'warning', title: en('catalog.sample.toastWarningTitle') });
    const keyB = api?.show({ tone: 'critical', title: en('catalog.sample.toastCriticalTitle') });
    expect(keyA).toBeTruthy();
    expect(keyB).toBeTruthy();
    expect(keyA).not.toBe(keyB);

    const region = ToastRegionObject.find(page);
    await region.expectCount(2);
    await expectNoAxeViolations();

    if (keyA !== undefined) {
      api?.close(keyA);
    }
    await region.expectCount(1);
    await region.expectContainsTitle(en('catalog.sample.toastCriticalTitle'));
    await region.expectMissingTitle(en('catalog.sample.toastWarningTitle'));
    await expectNoAxeViolations();
  });

  test('T6: useToast() outside ToastProvider throws the documented error', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      await expect(render(<BareConsumer />)).rejects.toThrow(
        'useToast must be used within a ToastProvider.',
      );
    } finally {
      errorSpy.mockRestore();
    }
  });

  test('T7: catalog state triggers toasts cleanly and captures toast shown while a Dialog is open', async () => {
    function DialogWithToast() {
      const [open, setOpen] = useState(false);
      const toast = useToast();
      return (
        <div>
          <DialogTrigger isOpen={open} onOpenChange={setOpen}>
            <Button data-testid="open-dialog">{en('catalog.sample.dialogOpen')}</Button>
            <Dialog title={en('catalog.sample.dialogTitle')}>
              <Button
                variant="secondary"
                data-testid="show-toast-in-dialog"
                onPress={() => {
                  toast.show({
                    tone: 'warning',
                    title: en('catalog.sample.toastWarningTitle'),
                    description: en('catalog.sample.toastWarningDescription'),
                  });
                }}
              >
                {en('catalog.sample.toastWarningTrigger')}
              </Button>
            </Dialog>
          </DialogTrigger>
        </div>
      );
    }

    await renderWithProviders(
      <PageFixture>
        <DialogWithToast />
      </PageFixture>,
    );
    await ButtonObject.find(page, {
      testId: 'open-dialog',
      name: en('catalog.sample.dialogOpen'),
    }).press();

    const dialog = DialogObject.find(page, { title: en('catalog.sample.dialogTitle') });
    await dialog.expectOpen();

    await dialog.action('show-toast-in-dialog', en('catalog.sample.toastWarningTrigger')).press();
    const region = ToastRegionObject.find(page);
    await region.expectAccessible();
    await region.expectCount(1);

    const toast = region.toast(0);
    await toast.expectAccessible();
    await toast.expectTone('warning');
    await toast.expectTitle('warning', en('catalog.sample.toastWarningTitle'));
    await toast.expectDescription(en('catalog.sample.toastWarningDescription'));
    await expectNoAxeViolations();
    await screenshot();

    await toast.dismiss();
    await region.expectAbsent();
    await dialog.expectOpen();
    await expectNoAxeViolations();
  });
});
