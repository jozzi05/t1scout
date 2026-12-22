import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { renderWithProviders, screenshot } from '../../test/render';
import { Icon } from './Icon';
import { IconObject } from './Icon.po';

describe('Icon', () => {
  test('default: renders decorative icon hidden from assistive technology', async () => {
    const { container, locator } = await renderWithProviders(
      <Icon name="info" data-testid="icon" />,
    );

    const icon = IconObject.find(locator);
    await icon.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('extra-small: renders xs decorative icon hidden from assistive technology', async () => {
    const { container, locator } = await renderWithProviders(
      <Icon name="info" size="xs" data-testid="icon" />,
    );

    const icon = IconObject.find(locator);
    await icon.expectAccessible();
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
