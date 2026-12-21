import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Badge } from './Badge';
import { BadgeObject } from './Badge.po';

const unreadCount = 3;
const unreadLabel = en('catalog.sample.badgeLabel', { count: unreadCount });
const highlightText = en('catalog.sample.badgeHighlight');

describe('Badge', () => {
  test('with-label: renders labelled badge accessibly', async () => {
    const { container, locator } = await renderWithProviders(
      <Badge label={unreadLabel}>{unreadCount}</Badge>,
    );

    const badge = BadgeObject.find(locator, { labelled: true });
    await badge.expectAccessible();
    await badge.expectAccessibleText(unreadLabel);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('without-label: renders unlabelled badge accessibly', async () => {
    const { container, locator } = await renderWithProviders(<Badge>{highlightText}</Badge>);

    const badge = BadgeObject.find(locator, { labelled: false });
    await badge.expectAccessible();
    await badge.expectAccessibleText(highlightText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('reads the label and hides the count when a label is set', async () => {
    const { container, locator } = await renderWithProviders(
      <Badge label={unreadLabel}>{unreadCount}</Badge>,
    );

    const badge = BadgeObject.find(locator, { labelled: true });
    await badge.expectAccessible();
    await badge.expectAccessibleText(unreadLabel);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('reads the visible text when there is no label', async () => {
    const { container, locator } = await renderWithProviders(<Badge>{highlightText}</Badge>);

    const badge = BadgeObject.find(locator);
    await badge.expectAccessible();
    await badge.expectAccessibleText(highlightText);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('finds two badges by their test ids', async () => {
    const { container, locator } = await renderWithProviders(
      <div>
        <Badge data-testid="unread-badge" label={unreadLabel}>
          {unreadCount}
        </Badge>
        <Badge data-testid="new-badge">{highlightText}</Badge>
      </div>,
    );

    const unread = BadgeObject.find(locator, { testId: 'unread-badge', labelled: true });
    const highlight = BadgeObject.find(locator, { testId: 'new-badge' });
    await unread.expectAccessible();
    await unread.expectAccessibleText(unreadLabel);
    await highlight.expectAccessible();
    await highlight.expectAccessibleText(highlightText);
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
