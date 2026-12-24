import { type ReactNode } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { Heading } from '../Heading/Heading';
import { Alert } from './Alert';
import { AlertObject } from './Alert.po';

function PageFixture({ children }: { children: ReactNode }) {
  return (
    <main>
      <Heading level={1}>{en('catalog.title')}</Heading>
      {children}
    </main>
  );
}

describe('Alert', () => {
  test('renders info tone with tone word, title, body, hidden mark, no role and no dismiss', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="info" title={en('catalog.sample.alertInfoTitle')}>
        {en('catalog.sample.alertInfoBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('info');
    await alert.expectTitle('info', en('catalog.sample.alertInfoTitle'));
    await alert.expectBody(en('catalog.sample.alertInfoBody'));
    await alert.expectNoDismiss();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders warning tone with tone word, title, body, hidden mark, no role and no dismiss', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="warning" title={en('catalog.sample.alertWarningTitle')}>
        {en('catalog.sample.alertWarningBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('warning');
    await alert.expectTitle('warning', en('catalog.sample.alertWarningTitle'));
    await alert.expectBody(en('catalog.sample.alertWarningBody'));
    await alert.expectNoDismiss();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders critical tone with tone word, title, body, hidden mark, no role and no dismiss', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="critical" title={en('catalog.sample.alertCriticalTitle')}>
        {en('catalog.sample.alertCriticalBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('critical');
    await alert.expectTitle('critical', en('catalog.sample.alertCriticalTitle'));
    await alert.expectBody(en('catalog.sample.alertCriticalBody'));
    await alert.expectNoDismiss();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders warning alert with action and no dismiss', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert
        tone="warning"
        title={en('catalog.sample.alertWarningTitle')}
        action={
          <Button variant="secondary" data-testid="alert-sample-action">
            {en('catalog.sample.alertActionLabel')}
          </Button>
        }
      >
        {en('catalog.sample.alertWarningBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('warning');
    await alert.expectTitle('warning', en('catalog.sample.alertWarningTitle'));
    await alert.expectBody(en('catalog.sample.alertWarningBody'));
    await alert
      .action('alert-sample-action', en('catalog.sample.alertActionLabel'))
      .expectAccessible();
    await alert.expectNoDismiss();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders critical alert with action, focuses the action with Tab', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert
        tone="critical"
        title={en('catalog.sample.alertCriticalTitle')}
        action={
          <Button variant="secondary" data-testid="alert-sample-action">
            {en('catalog.sample.alertActionLabel')}
          </Button>
        }
      >
        {en('catalog.sample.alertCriticalBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectTone('critical');
    await alert.expectTitle('critical', en('catalog.sample.alertCriticalTitle'));
    await alert.expectBody(en('catalog.sample.alertCriticalBody'));
    await userEvent.tab();
    await alert
      .action('alert-sample-action', en('catalog.sample.alertActionLabel'))
      .expectFocused();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders dismissible info alert with named dismiss button', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="info" title={en('catalog.sample.alertInfoTitle')} onDismiss={vi.fn()}>
        {en('catalog.sample.alertInfoBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('info');
    await alert.expectTitle('info', en('catalog.sample.alertInfoTitle'));
    await alert.expectBody(en('catalog.sample.alertInfoBody'));
    await alert.expectDismissVisible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders dismissible warning alert with named dismiss button', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="warning" title={en('catalog.sample.alertWarningTitle')} onDismiss={vi.fn()}>
        {en('catalog.sample.alertWarningBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('warning');
    await alert.expectTitle('warning', en('catalog.sample.alertWarningTitle'));
    await alert.expectBody(en('catalog.sample.alertWarningBody'));
    await alert.expectDismissVisible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders dismissible critical alert with named dismiss button', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="critical" title={en('catalog.sample.alertCriticalTitle')} onDismiss={vi.fn()}>
        {en('catalog.sample.alertCriticalBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole(null);
    await alert.expectTone('critical');
    await alert.expectTitle('critical', en('catalog.sample.alertCriticalTitle'));
    await alert.expectBody(en('catalog.sample.alertCriticalBody'));
    await alert.expectDismissVisible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('focuses the dismiss button of a critical alert with Tab and calls onDismiss once on Enter', async () => {
    const onDismiss = vi.fn();
    const { container, locator } = await renderWithProviders(
      <Alert tone="critical" title={en('catalog.sample.alertCriticalTitle')} onDismiss={onDismiss}>
        {en('catalog.sample.alertCriticalBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectDismissVisible();
    await userEvent.tab();
    await alert.expectDismissFocused();
    await expectNoAxeViolations(container);
    await screenshot();
    await userEvent.keyboard('{Enter}');
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  test('sets role status for info when announce is true and exposes text after mount', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="info" announce title={en('catalog.sample.alertInfoTitle')}>
        {en('catalog.sample.alertInfoBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole('status');
    await alert.expectTone('info');
    await expectNoAxeViolations(container);
  });

  test('sets role status for warning when announce is true and exposes text after mount', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="warning" announce title={en('catalog.sample.alertWarningTitle')}>
        {en('catalog.sample.alertWarningBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole('status');
    await alert.expectTone('warning');
    await expectNoAxeViolations(container);
  });

  test('sets role alert for critical when announce is true and exposes text after mount', async () => {
    const { container, locator } = await renderWithProviders(
      <Alert tone="critical" announce title={en('catalog.sample.alertCriticalTitle')}>
        {en('catalog.sample.alertCriticalBody')}
      </Alert>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectAccessible();
    await alert.expectRole('alert');
    await alert.expectTone('critical');
    await expectNoAxeViolations(container);
  });

  test('omits dismiss button when onDismiss is not provided', async () => {
    const { locator } = await renderWithProviders(
      <PageFixture>
        <Alert tone="info" title={en('catalog.sample.alertInfoTitle')} />
      </PageFixture>,
    );

    await AlertObject.find(locator).expectNoDismiss();
    await expectNoAxeViolations();
  });

  test('calls onDismiss once when dismiss button is clicked', async () => {
    const onDismiss = vi.fn();
    const { locator } = await renderWithProviders(
      <PageFixture>
        <Alert tone="info" title={en('catalog.sample.alertInfoTitle')} onDismiss={onDismiss} />
      </PageFixture>,
    );

    const alert = AlertObject.find(locator);
    await alert.expectDismissVisible();
    await expectNoAxeViolations();
    await alert.dismiss();
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  test('calls onDismiss once when Enter is pressed on dismiss button', async () => {
    const onDismiss = vi.fn();
    const { locator } = await renderWithProviders(
      <PageFixture>
        <Alert
          tone="warning"
          title={en('catalog.sample.alertWarningTitle')}
          onDismiss={onDismiss}
        />
      </PageFixture>,
    );

    const alert = AlertObject.find(locator);
    await expectNoAxeViolations();
    await alert.pressDismissKey('Enter');
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  test('calls onDismiss once when Space is pressed on dismiss button', async () => {
    const onDismiss = vi.fn();
    const { locator } = await renderWithProviders(
      <PageFixture>
        <Alert
          tone="critical"
          title={en('catalog.sample.alertCriticalTitle')}
          onDismiss={onDismiss}
        />
      </PageFixture>,
    );

    const alert = AlertObject.find(locator);
    await expectNoAxeViolations();
    await alert.pressDismissKey('Space');
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  test('Tab order visits action before dismiss', async () => {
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

  test('wraps long text without horizontal scroll', async () => {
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
