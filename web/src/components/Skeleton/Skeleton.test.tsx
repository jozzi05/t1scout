import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { renderWithProviders, screenshot } from '../../test/render';
import { Skeleton } from './Skeleton';
import skeletonCatalog from './Skeleton.catalog';
import { SkeletonObject } from './Skeleton.po';

describe('Skeleton', () => {
  describe('catalog states', () => {
    for (const state of skeletonCatalog.states) {
      test(`renders ${state.id} state accessibly`, async () => {
        const { container, locator } = await renderWithProviders(state.render());

        const skeleton = SkeletonObject.find(locator);
        await skeleton.expectAccessible();
        await skeleton.expectSingleStatus();
        if (state.id === 'block') {
          await skeleton.expectBlock();
        } else if (state.id === 'text-one-line') {
          await skeleton.expectLineCount(1);
        } else {
          await skeleton.expectLineCount(3);
        }

        await expectNoAxeViolations(container);
        await screenshot();
      });
    }
  });

  test('S1: exposes a status containing the loading text and hides the bars', async () => {
    const { container, locator } = await renderWithProviders(<Skeleton />);

    const skeleton = SkeletonObject.find(locator);
    await skeleton.expectAccessible();
    await skeleton.expectBarsHidden();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('S2: defaults to three lines and keeps one status per shape', async () => {
    const text = await renderWithProviders(<Skeleton />);
    const textSkeleton = SkeletonObject.find(text.locator);
    await textSkeleton.expectSingleStatus();
    await textSkeleton.expectLineCount(3);
    await expectNoAxeViolations(text.container);
    await screenshot();

    const one = await renderWithProviders(<Skeleton lines={1} />);
    const oneSkeleton = SkeletonObject.find(one.locator);
    await oneSkeleton.expectSingleStatus();
    await oneSkeleton.expectLineCount(1);
    await expectNoAxeViolations(one.container);
    await screenshot();

    const zero = await renderWithProviders(<Skeleton lines={0} />);
    const zeroSkeleton = SkeletonObject.find(zero.locator);
    await zeroSkeleton.expectSingleStatus();
    await zeroSkeleton.expectLineCount(1);
    await expectNoAxeViolations(zero.container);
    await screenshot();

    const nan = await renderWithProviders(<Skeleton lines={Number.NaN} />);
    const nanSkeleton = SkeletonObject.find(nan.locator);
    await nanSkeleton.expectSingleStatus();
    await nanSkeleton.expectLineCount(1);
    await expectNoAxeViolations(nan.container);
    await screenshot();

    const block = await renderWithProviders(<Skeleton shape="block" />);
    const blockSkeleton = SkeletonObject.find(block.locator);
    await blockSkeleton.expectSingleStatus();
    await blockSkeleton.expectBlock();
    await expectNoAxeViolations(block.container);
    await screenshot();
  });
});
