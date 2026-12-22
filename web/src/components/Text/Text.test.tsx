import { describe, test } from 'vitest';

import { expectNoAxeViolations } from '../../test/axe';
import { en, renderWithProviders, screenshot } from '../../test/render';
import { Text } from './Text';
import { TextObject } from './Text.po';

describe('Text', () => {
  test('body: renders a paragraph with body text', async () => {
    const { container, locator } = await renderWithProviders(
      <Text>{en('catalog.sample.cardBody')}</Text>,
    );

    const text = TextObject.find(locator);
    await text.expectAccessible();
    await text.expectText(en('catalog.sample.cardBody'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('muted: renders a paragraph with muted text', async () => {
    const { container, locator } = await renderWithProviders(
      <Text variant="muted">{en('app.tagline')}</Text>,
    );

    const text = TextObject.find(locator);
    await text.expectAccessible();
    await text.expectText(en('app.tagline'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('small: renders a paragraph with small text', async () => {
    const { container, locator } = await renderWithProviders(
      <Text variant="small">{en('catalog.sample.dialogDescription')}</Text>,
    );

    const text = TextObject.find(locator);
    await text.expectAccessible();
    await text.expectText(en('catalog.sample.dialogDescription'));
    await expectNoAxeViolations(container);
    await screenshot();
  });

  test('inline-span: renders inside a paragraph and is not a paragraph itself', async () => {
    const { container, locator } = await renderWithProviders(
      <Text data-testid="paragraph">
        <Text as="span" variant="muted" data-testid="inline-text">
          {en('catalog.sample.pillLabel')}
        </Text>{' '}
        {en('catalog.sample.pillValue')}
      </Text>,
    );

    const paragraph = TextObject.find(locator, { testId: 'paragraph' });
    const inlineText = TextObject.find(locator, { testId: 'inline-text', as: 'span' });
    await paragraph.expectAccessible();
    await inlineText.expectAccessible();
    await inlineText.expectText(en('catalog.sample.pillLabel'));
    await paragraph.expectText(
      `${en('catalog.sample.pillLabel')} ${en('catalog.sample.pillValue')}`,
    );
    await expectNoAxeViolations(container);
    await screenshot();
  });
});
