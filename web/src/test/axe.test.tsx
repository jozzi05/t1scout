import { describe, expect, test } from 'vitest';
import { render } from 'vitest-browser-react';

import { expectNoAxeViolations } from './axe';

describe('expectNoAxeViolations', () => {
  test('fails for an image without a text alternative', async () => {
    // eslint-disable-next-line jsx-a11y-x/alt-text -- the missing alt text is what this test is about
    const screen = await render(<img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" />);
    await expect(expectNoAxeViolations(screen.container)).rejects.toThrow(/image-alt/);
  });

  test('passes for accessible markup', async () => {
    const screen = await render(<button type="button">Save</button>);
    await expectNoAxeViolations(screen.container);
  });
});
