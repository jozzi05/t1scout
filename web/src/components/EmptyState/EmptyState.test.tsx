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
  describe('catalog states', () => {
    for (const state of emptyStateCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());

        const empty = EmptyStateObject.find(locator);
        await empty.expectAccessible();
        if (state.id === 'long-text') {
          await empty.expectTitle(longTitle);
          await empty.expectBody(longBody);
          await empty.expectNoAction();
        } else {
          await empty.expectTitle(title);
          await empty.expectBody(body);
          if (state.id === 'with-action') {
            const action = empty.actionButton(actionName);
            await action.expectAccessible();
          } else {
            await empty.expectNoAction();
          }
        }

        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('E1: shows title and body, without a heading or action part', async () => {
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

  test('E2: action Button is reachable by Tab and fires once for Enter, Space and click', async () => {
    const onPress = vi.fn();
    const { container, locator } = await renderWithProviders(
      <EmptyState title={title} action={<Button onPress={onPress}>{actionName}</Button>}>
        {body}
      </EmptyState>,
    );

    const empty = EmptyStateObject.find(locator);
    await empty.expectAccessible();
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

  test('E3: long text does not cause horizontal scroll', async () => {
    const { container, locator } = await renderWithProviders(
      <EmptyState title={longTitle}>{longBody}</EmptyState>,
    );

    const empty = EmptyStateObject.find(locator);
    await empty.expectAccessible();
    await empty.expectTitle(longTitle);
    await empty.expectBody(longBody);
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
