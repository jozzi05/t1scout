import { afterEach, describe, expect, test, vi } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { TimeAgo } from './TimeAgo';
import timeAgoCatalog from './TimeAgo.catalog';
import { TimeAgoObject } from './TimeAgo.po';

const rtf = new Intl.RelativeTimeFormat('en', { numeric: 'auto' });

function expectedStateText(stateId: string): string {
  switch (stateId) {
    case 'just-now':
    case 'future':
      return en('glucose.justNow');
    case 'minutes-ago':
      return rtf.format(-5, 'minute');
    case 'hours-ago':
      return rtf.format(-3, 'hour');
    case 'days-ago':
      return rtf.format(-2, 'day');
    default:
      throw new Error(`Unhandled catalog state: ${stateId}`);
  }
}

describe('TimeAgo', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  describe('catalog states', () => {
    for (const state of timeAgoCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());
        const timeAgo = TimeAgoObject.find(locator);
        if (state.id === 'invalid-date') {
          await timeAgo.expectPlaceholder(en('glucose.noReadingLabel'));
        } else {
          await timeAgo.expectAccessible();
          await timeAgo.expectTextContent(expectedStateText(state.id));
        }
        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('renders ISO 8601 UTC dateTime attribute', async () => {
    const date = new Date('2026-12-21T11:55:00.000Z');
    const now = new Date('2026-12-21T12:00:00.000Z');
    const { locator } = await renderWithProviders(<TimeAgo date={date} now={now} />);
    const timeAgo = TimeAgoObject.find(locator);
    await timeAgo.expectAccessible();
    await timeAgo.expectDateTime('2026-12-21T11:55:00.000Z');
    await timeAgo.expectTextContent(rtf.format(-5, 'minute'));
  });

  test.each([Number.NaN, 1e16, -1e16])(
    'handles invalid or out-of-range numeric timestamp %s as placeholder without throwing',
    async (value) => {
      const { container, locator } = await renderWithProviders(<TimeAgo date={value} />);
      const timeAgo = TimeAgoObject.find(locator);
      await timeAgo.expectPlaceholder(en('glucose.noReadingLabel'));
      await expectNoAxeViolations(container);
    },
  );

  test('advances after a minute when now prop is omitted', async () => {
    vi.useFakeTimers();
    const start = new Date('2026-12-21T12:00:00.000Z');
    vi.setSystemTime(start);

    const { locator, unmount } = await renderWithProviders(<TimeAgo date={start} />);
    const timeAgo = TimeAgoObject.find(locator);
    await timeAgo.expectTextContent(en('glucose.justNow'));

    await vi.advanceTimersByTimeAsync(60_000);
    await timeAgo.expectTextContent(rtf.format(-1, 'minute'));

    await unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  test('updates immediately to current time when switching from fixed now to live', async () => {
    vi.useFakeTimers();
    const mountTime = new Date('2026-12-21T12:00:00.000Z');
    const laterTime = new Date('2026-12-21T12:05:00.000Z');
    vi.setSystemTime(mountTime);

    const screen = await renderWithProviders(<TimeAgo date={mountTime} now={mountTime} />);
    const timeAgo = TimeAgoObject.find(screen.locator);
    await timeAgo.expectTextContent(en('glucose.justNow'));

    vi.setSystemTime(laterTime);
    await screen.rerender(<TimeAgo date={mountTime} />);
    await vi.advanceTimersByTimeAsync(0);
    await timeAgo.expectTextContent(rtf.format(-5, 'minute'));

    await screen.unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  test('does not register a timer when fixed now prop is provided', async () => {
    vi.useFakeTimers();
    const now = new Date('2026-12-21T12:00:00.000Z');
    const date = new Date('2026-12-21T11:58:00.000Z');

    const { locator } = await renderWithProviders(<TimeAgo date={date} now={now} />);
    const timeAgo = TimeAgoObject.find(locator);
    await timeAgo.expectTextContent(rtf.format(-2, 'minute'));
    expect(vi.getTimerCount()).toBe(0);
  });
});
