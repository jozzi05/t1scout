import { describe, expect, test, vi } from 'vitest';
import { userEvent } from 'vitest/browser';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Button } from '../Button/Button';
import { EmptyState } from './EmptyState';
import emptyStateCatalog from './EmptyState.catalog';
import { EmptyStateObject } from './EmptyState.po';

const title = en('catalog.sample.emptyStateTitle');
const body = en('catalog.sample.emptyStateBody');
const actionName = en('catalog.sample.emptyStateAction');
const longTitle = en('catalog.sample.emptyStateLongTitle');
const longBody = en('catalog.sample.emptyStateLongBody');

describe('EmptyState', () => {
  test('catalog entries have no axe violations', async () => {
    for (const state of emptyStateCatalog.states) {
      const { container, unmount } = await renderWithProviders(state.render());
      await expectNoAxeViolations(container);
      await unmount();
    }
  });

  test('renders title only, with no body, action, heading or landmark', async () => {
    const { container, locator } = await renderWithProviders(<EmptyState title={title} />);

    const empty = EmptyStateObject.find(locator);
    await empty.expectAccessible();
    await empty.expectTitle(title);
    await empty.expectNoBody();
    await empty.expectNoAction();
    await empty.expectNoHeading();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('shows title and body, without a heading, landmark or action part', async () => {
    const { container, locator } = await renderWithProviders(
      <EmptyState title={title}>{body}</EmptyState>,
    );

    const empty = EmptyStateObject.find(locator);
    await empty.expectAccessible();
    await empty.expectTitle(title);
    await empty.expectBody(body);
    await empty.expectNoHeading();
    await empty.expectNoAction();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('action Button is reachable by Tab and fires once for Enter, Space and click', async () => {
    const onPress = vi.fn();
    const { container, locator } = await renderWithProviders(
      <EmptyState title={title} action={<Button onPress={onPress}>{actionName}</Button>}>
        {body}
      </EmptyState>,
    );

    const empty = EmptyStateObject.find(locator);
    await empty.expectAccessible();
    await empty.expectTitle(title);
    await empty.expectBody(body);
    const action = empty.actionButton(actionName);
    await action.expectAccessible();

    await userEvent.tab();
    await action.expectFocused();

    await userEvent.keyboard('{Enter}');
    expect(onPress).toHaveBeenCalledTimes(1);

    await userEvent.keyboard(' ');
    expect(onPress).toHaveBeenCalledTimes(2);

    await action.press();
    expect(onPress).toHaveBeenCalledTimes(3);

    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders long title and body text', async () => {
    const { container, locator } = await renderWithProviders(
      <EmptyState title={longTitle}>{longBody}</EmptyState>,
    );

    const empty = EmptyStateObject.find(locator);
    await empty.expectAccessible();
    await empty.expectTitle(longTitle);
    await empty.expectBody(longBody);
    await empty.expectNoAction();
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
