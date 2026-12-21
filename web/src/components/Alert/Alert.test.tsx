import type { ReactNode } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { ButtonObject } from '../Button/Button.po';
import { Alert } from './Alert';
import alertCatalog from './Alert.catalog';
import { AlertObject } from './Alert.po';

function PageFixture({ children }: { children: ReactNode }) {
  return (
    <main>
      <h1>{en('catalog.title')}</h1>
      {children}
    </main>
  );
}

describe('Alert', () => {
  describe('catalog states', () => {
    for (const state of alertCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());
        const alert = AlertObject.find(locator);

        await alert.expectAccessible();
        await alert.expectRole(null);

        if (state.id === 'info') {
          await alert.expectTone('info');
          await alert.expectTitle('info', en('catalog.sample.alertInfoTitle'));
          await alert.expectBody(en('catalog.sample.alertInfoBody'));
          await alert.expectNoDismiss();
        } else if (state.id === 'warning') {
          await alert.expectTone('warning');
          await alert.expectTitle('warning', en('catalog.sample.alertWarningTitle'));
          await alert.expectBody(en('catalog.sample.alertWarningBody'));
          await alert.expectNoDismiss();
        } else if (state.id === 'critical') {
          await alert.expectTone('critical');
          await alert.expectTitle('critical', en('catalog.sample.alertCriticalTitle'));
          await alert.expectBody(en('catalog.sample.alertCriticalBody'));
          await alert.expectNoDismiss();
        } else if (state.id === 'with-action') {
          await alert.expectTone('warning');
          await alert.expectTitle('warning', en('catalog.sample.alertWarningTitle'));
          await alert
            .action('alert-sample-action', en('catalog.sample.alertActionLabel'))
            .expectAccessible();
          await alert.expectNoDismiss();
        } else if (state.id === 'dismissible') {
          await alert.expectTone('info');
          await alert.expectTitle('info', en('catalog.sample.alertInfoTitle'));
          await alert.expectDismissVisible();
        }

        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('A1: renders tone word, title, body, hidden mark and no live role by default for each tone', async () => {
    for (const tone of ['info', 'warning', 'critical'] as const) {
      const { container, locator } = await renderWithProviders(
        <Alert tone={tone} title={en('catalog.sample.alertInfoTitle')}>
          {en('catalog.sample.alertInfoBody')}
        </Alert>,
      );

      const alert = AlertObject.find(locator);
      await alert.expectAccessible();
      await alert.expectTone(tone);
      await alert.expectTitle(tone, en('catalog.sample.alertInfoTitle'));
      await alert.expectBody(en('catalog.sample.alertInfoBody'));
      await alert.expectRole(null);
      await expectNoAxeViolations(container);
    }
  });

  test('A2: sets role alert for critical and status for info/warning when announce is true and exposes text after mount', async () => {
    const cases = [
      { tone: 'info', role: 'status' },
      { tone: 'warning', role: 'status' },
      { tone: 'critical', role: 'alert' },
    ] as const;

    for (const { tone, role } of cases) {
      const { container, locator } = await renderWithProviders(
        <Alert tone={tone} announce title={en('catalog.sample.alertInfoTitle')}>
          {en('catalog.sample.alertInfoBody')}
        </Alert>,
      );

      const alert = AlertObject.find(locator);
      await alert.expectAccessible();
      await alert.expectRole(role);
      await alert.expectTone(tone);
      await expectNoAxeViolations(container);
    }
  });

  test('A3: dismiss button is named and calls onDismiss once on click, Enter and Space; omitted without onDismiss', async () => {
    const noDismiss = await renderWithProviders(
      <PageFixture>
        <Alert tone="info" title={en('catalog.sample.alertInfoTitle')} />
      </PageFixture>,
    );
    await AlertObject.find(noDismiss.locator).expectNoDismiss();
    await expectNoAxeViolations();
    await noDismiss.unmount();

    const onClick = vi.fn();
    const clickRender = await renderWithProviders(
      <PageFixture>
        <Alert tone="info" title={en('catalog.sample.alertInfoTitle')} onDismiss={onClick} />
      </PageFixture>,
    );
    const clickAlert = AlertObject.find(clickRender.locator);
    await clickAlert.expectDismissVisible();
    await expectNoAxeViolations();
    await clickAlert.dismiss();
    expect(onClick).toHaveBeenCalledTimes(1);
    await clickRender.unmount();

    const onEnter = vi.fn();
    const enterRender = await renderWithProviders(
      <PageFixture>
        <Alert tone="warning" title={en('catalog.sample.alertWarningTitle')} onDismiss={onEnter} />
      </PageFixture>,
    );
    const enterAlert = AlertObject.find(enterRender.locator);
    await expectNoAxeViolations();
    await enterAlert.pressDismissKey('Enter');
    expect(onEnter).toHaveBeenCalledTimes(1);
    await enterRender.unmount();

    const onSpace = vi.fn();
    const spaceRender = await renderWithProviders(
      <PageFixture>
        <Alert
          tone="critical"
          title={en('catalog.sample.alertCriticalTitle')}
          onDismiss={onSpace}
        />
      </PageFixture>,
    );
    const spaceAlert = AlertObject.find(spaceRender.locator);
    await expectNoAxeViolations();
    await spaceAlert.pressDismissKey('Space');
    expect(onSpace).toHaveBeenCalledTimes(1);
  });

  test('A3b: dismissible catalog state moves focus to the show-alert button after dismiss', async () => {
    const dismissibleState = alertCatalog.states.find((s) => s.id === 'dismissible');
    if (dismissibleState === undefined) {
      throw new Error('Alert catalog is missing its dismissible state.');
    }

    const { locator } = await renderWithProviders(
      <PageFixture>{dismissibleState.render()}</PageFixture>,
    );
    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.dismiss();

    const showAgain = ButtonObject.find(locator, {
      testId: 'alert-show-again',
      name: en('catalog.sample.alertShowAgain'),
    });
    await showAgain.expectAccessible();
    await showAgain.expectFocused();
    await expectNoAxeViolations();
    await screenshot();
  });

  test('A4: Tab order visits action before dismiss', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert
        tone="warning"
        title={en('catalog.sample.alertWarningTitle')}
        action={
          <Button variant="secondary" data-testid="alert-action-btn">
            {en('catalog.sample.alertActionLabel')}
          </Button>
        }
        onDismiss={vi.fn()}
      >
        {en('catalog.sample.alertWarningBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    const actionButton = alert.action('alert-action-btn', en('catalog.sample.alertActionLabel'));

    await userEvent.tab();
    await actionButton.expectFocused();
    await userEvent.tab();
    await alert.expectDismissFocused();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('A5: wraps long text without horizontal scroll', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="critical" title={en('catalog.sample.alertLongTitle')} onDismiss={vi.fn()}>
        {en('catalog.sample.alertLongBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectTone('critical');
    await alert.expectTitle('critical', en('catalog.sample.alertLongTitle'));
    await alert.expectBody(en('catalog.sample.alertLongBody'));
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
