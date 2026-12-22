import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../test/axe';
import { renderWithProviders, screenshot } from '../test/render';
import { NotFoundPage } from './NotFoundPage';
import { NotFoundPageObject } from './NotFoundPage.po';

describe('NotFoundPage', () => {
  test('renders heading, EmptyState title and body, and home link pointing to /', async () => {
    const { container, locator } = await renderWithProviders(<NotFoundPage />);

    const notFound = NotFoundPageObject.find(locator);
    await notFound.expectAccessible();

    await expectNoAxeViolations(container);
    await screenshot();
  });
});
