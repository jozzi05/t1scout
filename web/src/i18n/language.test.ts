import { afterEach, describe, expect, test } from 'vitest';

import { createI18n, syncDocumentLanguage } from '.';

describe('syncDocumentLanguage', () => {
  let stop = () => {};
  afterEach(() => {
    stop();
  });

  test('sets <html lang> to the active language and follows changes', async () => {
    const i18n = createI18n('pl');
    stop = syncDocumentLanguage(i18n);
    expect(document.documentElement.lang).toBe('pl');

    await i18n.changeLanguage('en');
    expect(document.documentElement.lang).toBe('en');
  });

  test('stops following after the returned function is called', async () => {
    const root = document.createElement('html');
    const i18n = createI18n('en');
    syncDocumentLanguage(i18n, root)();

    await i18n.changeLanguage('pl');
    expect(root.lang).toBe('en');
  });
});
