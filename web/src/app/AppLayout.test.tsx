import { onlineManager, type QueryClient } from '@tanstack/react-query';
import { describe, expect, onTestFinished, test, vi } from 'vitest';
import { page } from 'vitest/browser';

import { AppPage } from '../App.po';
import { healthQueryKey } from '../api/health';
import { createQueryClient } from '../api/queryClient';
import { createMockApiClient, type MockApiHandlers } from '../test/api';
import { expectNoAxeViolations } from '../test/axe';
import { en, renderApp, screenshot } from '../test/render';

type HealthAnswer = NonNullable<NonNullable<MockApiHandlers['/healthz']>['get']>;

const ok: HealthAnswer = () => ({ status: 200, body: { status: 'ok' } });
const unavailable: HealthAnswer = () => ({ status: 503, body: { status: 'unavailable' } });
const noAnswer: HealthAnswer = () => Promise.reject(new TypeError('Failed to fetch'));
const neverAnswers: HealthAnswer = () => new Promise<never>(() => undefined);
const answerWith =
  (status: number): HealthAnswer =>
  () =>
    new Response(null, { status });

/**
 * A mocked server whose `/healthz` gives `answers` in turn (the last one from then on) and counts calls.
 * `answer()` switches what every later call gets.
 */
function healthServer(...answers: [HealthAnswer, ...HealthAnswer[]]) {
  let queue = answers;
  let calls = 0;
  const apiClient = createMockApiClient({
    '/healthz': {
      get: (request) => {
        const next = queue[Math.min(calls, queue.length - 1)] ?? ok;
        calls += 1;
        return next(request);
      },
    },
  });
  return {
    apiClient,
    calls: () => calls,
    answer: (next: HealthAnswer) => {
      queue = [next];
      calls = 0;
    },
  };
}

/** Real retry policy (one retry for network errors and 5xx) without waiting between tries. */
function retryingQueryClient() {
  return createQueryClient({ retryDelay: 0 });
}

/** Lets TanStack Query's batched notifications (a `setTimeout(0)`) reach React before checking. */
function nextMacrotask(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

/** Waits for a real answer; the status alone is `success` from the start (initial data). */
async function expectAnswered(queryClient: QueryClient) {
  await expect
    .poll(() => queryClient.getQueryState(healthQueryKey)?.dataUpdatedAt)
    .toBeGreaterThan(0);
}

function stubOnline(value: boolean) {
  const spy = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(value);
  onTestFinished(() => {
    spy.mockRestore();
  });
  return spy;
}

describe('AppLayout connection notice', () => {
  test('server-unreachable: device online, server not answering shows the server notice', async () => {
    stubOnline(true);
    const server = healthServer(noAnswer);
    const { locator } = await renderApp({
      apiClient: server.apiClient,
      queryClient: retryingQueryClient(),
    });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectStatusRegion();
    const alert = app.shell.statusAlert('server-unreachable-alert');
    await alert.expectAccessible();
    await alert.expectTone('warning');
    await alert.expectTitle('warning', en('serverUnreachable.title'));
    await alert.expectBody(en('serverUnreachable.body'));
    await app.shell.statusAlert('offline-alert').expectAbsent();

    await expectNoAxeViolations();
    await screenshot();
  });

  test('server-unreachable-since: after an answer, a 503 shows when the server last answered', async () => {
    stubOnline(true);
    const server = healthServer(ok);
    const queryClient = retryingQueryClient();
    const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await expectAnswered(queryClient);
    const answeredAt = queryClient.getQueryState(healthQueryKey)?.dataUpdatedAt ?? 0;

    server.answer(unavailable);
    // Runs the next check as the interval would.
    await queryClient.refetchQueries({ queryKey: healthQueryKey });

    const alert = app.shell.statusAlert('server-unreachable-alert');
    await alert.expectAccessible();
    await alert.expectTitle('warning', en('serverUnreachable.title'));
    await alert.expectBody(en('serverUnreachable.bodySince', { time: new Date(answeredAt) }));

    await expectNoAxeViolations();
    await screenshot();
  });

  test('server answers again: the notice goes away without a reload', async () => {
    stubOnline(true);
    const server = healthServer(noAnswer);
    const queryClient = retryingQueryClient();
    const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.statusAlert('server-unreachable-alert').expectAccessible();

    server.answer(ok);
    // Runs the next check as the interval would (the interval itself: useServerStatus.test.tsx).
    await queryClient.refetchQueries({ queryKey: healthQueryKey });

    await app.shell.statusAlert('server-unreachable-alert').expectAbsent();
    await app.shell.expectStatusEmpty();
    await app.expectPage(
      'dashboard-heading',
      en('pages.dashboard.title'),
      en('pages.dashboard.placeholder'),
    );

    await expectNoAxeViolations();
  });

  test('server still down: the notice stays while the next check is running', async () => {
    stubOnline(true);
    const server = healthServer(noAnswer);
    const queryClient = retryingQueryClient();
    const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    const alert = app.shell.statusAlert('server-unreachable-alert');
    await alert.expectAccessible();

    server.answer(neverAnswers);
    void queryClient.refetchQueries({ queryKey: healthQueryKey });
    await expect.poll(() => server.calls()).toBe(1);
    await nextMacrotask();

    await alert.expectTitle('warning', en('serverUnreachable.title'));
    await alert.expectBody(en('serverUnreachable.body'));

    await expectNoAxeViolations();
  });

  test.each([{ status: 401 }, { status: 403 }])(
    'server answers $status: not shown as "can\'t be reached"',
    async ({ status }) => {
      stubOnline(true);
      const server = healthServer(answerWith(status));
      const queryClient = retryingQueryClient();
      const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

      const app = AppPage.find(locator);
      await app.expectAccessible();
      await expect.poll(() => queryClient.getQueryState(healthQueryKey)?.status).toBe('error');
      await nextMacrotask();

      await app.shell.expectStatusRegion();
      await app.shell.expectStatusEmpty();

      await expectNoAxeViolations();
    },
  );

  test('announced: the notice is inserted into the status region that was already there', async () => {
    stubOnline(true);
    const server = healthServer(ok);
    const queryClient = retryingQueryClient();
    const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.expectStatusRegion();
    await expectAnswered(queryClient);
    await nextMacrotask();
    await app.shell.expectStatusEmpty();
    const statusNode = await app.shell.captureStatusNode();

    server.answer(noAnswer);
    // Runs the next check as the interval would.
    await queryClient.refetchQueries({ queryKey: healthQueryKey });

    const alert = app.shell.statusAlert('server-unreachable-alert');
    await alert.expectAccessible();
    await alert.expectTitle('warning', en('serverUnreachable.title'));
    // Polite announcement by the live region present since the first render; the alert adds no own role.
    await app.shell.expectStatusRegion();
    await app.shell.expectStatusSameNode(statusNode);
    await alert.expectRole(null);

    await expectNoAxeViolations();
  });

  test('device goes offline while the server notice is up: the device wording replaces it', async () => {
    const online = stubOnline(true);
    onTestFinished(() => {
      // The offline event also switches TanStack Query's global onlineManager.
      onlineManager.setOnline(true);
    });
    const server = healthServer(noAnswer);
    const { locator } = await renderApp({
      apiClient: server.apiClient,
      queryClient: retryingQueryClient(),
    });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.statusAlert('server-unreachable-alert').expectAccessible();

    online.mockReturnValue(false);
    window.dispatchEvent(new Event('offline'));

    const alert = app.shell.statusAlert('offline-alert');
    await alert.expectAccessible();
    await alert.expectTitle('warning', en('offline.title'));
    await alert.expectBody(en('offline.body'));
    await app.shell.statusAlert('server-unreachable-alert').expectAbsent();

    await expectNoAxeViolations();
  });

  test('one short failure: the retry succeeds and no notice is shown', async () => {
    stubOnline(true);
    const server = healthServer(noAnswer, ok);
    const queryClient = retryingQueryClient();
    const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await expectAnswered(queryClient);
    expect(server.calls()).toBe(2);
    await nextMacrotask();

    await app.shell.expectStatusRegion();
    await app.shell.expectStatusEmpty();

    await expectNoAxeViolations();
  });

  test('rendered offline: no server check until the device is back, then no false notice', async () => {
    const online = stubOnline(false);
    const server = healthServer(ok);
    const queryClient = retryingQueryClient();
    const { locator } = await renderApp({ apiClient: server.apiClient, queryClient });

    const app = AppPage.find(locator);
    await app.expectAccessible();
    await app.shell.statusAlert('offline-alert').expectAccessible();
    await nextMacrotask();
    expect(server.calls()).toBe(0);

    online.mockReturnValue(true);
    window.dispatchEvent(new Event('online'));

    await expectAnswered(queryClient);
    expect(server.calls()).toBe(1);
    await nextMacrotask();
    await app.shell.expectStatusEmpty();

    await expectNoAxeViolations();
  });

  test('server notice in Polish at 320px width has no horizontal overflow or axe violations', async () => {
    stubOnline(true);
    await page.viewport(320, 640);
    const server = healthServer(noAnswer);
    const { locator, i18n } = await renderApp({
      apiClient: server.apiClient,
      queryClient: retryingQueryClient(),
    });
    const app = AppPage.find(locator);
    await app.expectAccessible();

    await i18n.changeLanguage('pl');

    await app.expectDocumentLanguage('pl');
    await app.shell.expectStatusRegion();
    const alert = app.shell.statusAlert('server-unreachable-alert');
    await alert.expectAccessible();
    await alert.expectBody(i18n.t('serverUnreachable.body'));

    await expectNoAxeViolations();
    await screenshot();
  });
});
