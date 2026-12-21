import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { ErrorState } from './ErrorState';
import errorStateCatalog from './ErrorState.catalog';
import { ErrorStateObject } from './ErrorState.po';

const defaultTitle = en('errorState.title');
const customTitle = en('catalog.sample.errorStateCustomTitle');
const body = en('catalog.sample.errorStateBody');

describe('ErrorState', () => {
  test('catalog entries have no axe violations', async () => {
    for (const state of errorStateCatalog.states) {
      const { container, unmount } = await renderWithProviders(state.render());
      await expectNoAxeViolations(container);
      await unmount();
    }
  });

  test('uses the default title and omits retry without onRetry', async () => {
    const { container, locator } = await renderWithProviders(<ErrorState>{body}</ErrorState>);

    const error = ErrorStateObject.find(locator);
    await error.expectAccessible();
    await error.expectTitle(defaultTitle);
    await error.expectBody(body);
    await error.expectNoRetry();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('accepts a custom title and omits retry without onRetry', async () => {
    const { container, locator } = await renderWithProviders(
      <ErrorState title={customTitle}>{body}</ErrorState>,
    );

    const error = ErrorStateObject.find(locator);
    await error.expectAccessible();
    await error.expectTitle(customTitle);
    await error.expectBody(body);
    await error.expectNoRetry();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('retry Button is named from the catalog and fires once for click, Enter and Space', async () => {
    const onRetry = vi.fn();
    const { container, locator } = await renderWithProviders(
      <ErrorState onRetry={onRetry}>{body}</ErrorState>,
    );

    const error = ErrorStateObject.find(locator);
    await error.expectAccessible();
    await error.expectTitle(defaultTitle);
    await error.expectBody(body);
    await error.expectRetrying(false);

    await userEvent.tab();
    await error.retryButton.expectFocused();
    await userEvent.keyboard('{Enter}');
    expect(onRetry).toHaveBeenCalledTimes(1);

    await userEvent.keyboard(' ');
    expect(onRetry).toHaveBeenCalledTimes(2);

    await error.retry();
    expect(onRetry).toHaveBeenCalledTimes(3);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('pending retry ignores presses and keeps focus after a keyboard press', async () => {
    const onRetry = vi.fn();
    const screen = await renderWithProviders(<ErrorState onRetry={onRetry}>{body}</ErrorState>);

    const error = ErrorStateObject.find(screen.locator);
    await error.expectAccessible();
    await error.expectTitle(defaultTitle);
    await error.expectBody(body);
    await error.expectRetrying(false);

    await userEvent.tab();
    await error.retryButton.expectFocused();
    await userEvent.keyboard('{Enter}');
    expect(onRetry).toHaveBeenCalledTimes(1);

    await screen.rerender(
      <ErrorState onRetry={onRetry} isRetrying>
        {body}
      </ErrorState>,
    );
    await error.expectRetrying(true);
    await error.retryButton.expectFocused();

    await error.retryButton.pressIgnoringState();
    expect(onRetry).toHaveBeenCalledTimes(1);

    await userEvent.keyboard('{Enter}');
    await userEvent.keyboard(' ');
    expect(onRetry).toHaveBeenCalledTimes(1);

    await expectNoAxeViolations(screen.container);
    await screenshot();
  });
});
