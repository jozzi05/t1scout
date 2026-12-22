import { describe, expect, test, vi } from 'vitest';

import { expectNoAxeViolations } from '../test/axe';
import { renderWithProviders, screenshot } from '../test/render';
import { RouteErrorFallback } from './RouteErrorFallback';
import { RouteErrorFallbackObject } from './RouteErrorFallback.po';

describe('RouteErrorFallback', () => {
  test('renders heading and ErrorState without leaking raw error text', async () => {
    const { container, locator } = await renderWithProviders(
      <RouteErrorFallback isChunkError={false} onReload={vi.fn()} onRetry={vi.fn()} />,
    );

    const fallback = RouteErrorFallbackObject.find(locator);
    await fallback.expectAccessible();
    await fallback.expectNoText('render failed');

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('calls onReload when Retry is pressed for a chunk error', async () => {
    const onReload = vi.fn();
    const onRetry = vi.fn();
    const { container, locator } = await renderWithProviders(
      <RouteErrorFallback isChunkError={true} onReload={onReload} onRetry={onRetry} />,
    );

    const fallback = RouteErrorFallbackObject.find(locator);
    await fallback.expectAccessible();
    await fallback.retry();

    expect(onReload).toHaveBeenCalledOnce();
    expect(onRetry).not.toHaveBeenCalled();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('calls onRetry when Retry is pressed for a non-chunk error', async () => {
    const onReload = vi.fn();
    const onRetry = vi.fn();
    const { container, locator } = await renderWithProviders(
      <RouteErrorFallback isChunkError={false} onReload={onReload} onRetry={onRetry} />,
    );

    const fallback = RouteErrorFallbackObject.find(locator);
    await fallback.expectAccessible();
    await fallback.retry();

    expect(onRetry).toHaveBeenCalledOnce();
    expect(onReload).not.toHaveBeenCalled();
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
