import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { renderWithProviders, screenshot } from '../../test/render';
import { Skeleton } from './Skeleton';
import skeletonCatalog from './Skeleton.catalog';
import { SkeletonObject } from './Skeleton.po';

describe('Skeleton', () => {
  test('catalog entries have no axe violations', async () => {
    for (const state of skeletonCatalog.states) {
      const { container, unmount } = await renderWithProviders(state.render());
      await expectNoAxeViolations(container);
      await unmount();
    }
  });

  test('defaults to three lines with a single status and hidden bars', async () => {
    const { container, locator } = await renderWithProviders(<Skeleton />);

    const skeleton = SkeletonObject.find(locator);
    await skeleton.expectAccessible();
    await skeleton.expectSingleStatus();
    await skeleton.expectBarsHidden();
    await skeleton.expectLineCount(3);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders a single text line', async () => {
    const { container, locator } = await renderWithProviders(<Skeleton lines={1} />);

    const skeleton = SkeletonObject.find(locator);
    await skeleton.expectAccessible();
    await skeleton.expectSingleStatus();
    await skeleton.expectLineCount(1);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('clamps zero lines to one line', async () => {
    const { container, locator } = await renderWithProviders(<Skeleton lines={0} />);

    const skeleton = SkeletonObject.find(locator);
    await skeleton.expectAccessible();
    await skeleton.expectSingleStatus();
    await skeleton.expectLineCount(1);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('clamps NaN lines to one line', async () => {
    const { container, locator } = await renderWithProviders(<Skeleton lines={Number.NaN} />);

    const skeleton = SkeletonObject.find(locator);
    await skeleton.expectAccessible();
    await skeleton.expectSingleStatus();
    await skeleton.expectLineCount(1);
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('renders block shape with a single status and hidden bar', async () => {
    const { container, locator } = await renderWithProviders(<Skeleton shape="block" />);

    const skeleton = SkeletonObject.find(locator);
    await skeleton.expectAccessible();
    await skeleton.expectSingleStatus();
    await skeleton.expectBarsHidden();
    await skeleton.expectBlock();
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
