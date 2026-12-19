import './styles.css';

import { I18nextProvider } from 'react-i18next';
import { describe, expect, test } from 'vitest';
import { page } from 'vitest/browser';
import { render } from 'vitest-browser-react';

import { App } from './App';
import { createI18n, type Language } from './i18n';

function renderIn(lng: Language) {
  return render(
    <I18nextProvider i18n={createI18n(lng)}>
      <App />
    </I18nextProvider>,
  );
}

describe('App', () => {
  test('shows the app name as the page heading and the English tagline', async () => {
    await renderIn('en');
    await expect.element(page.getByRole('heading', { level: 1, name: 't1scout' })).toBeVisible();
    await expect.element(page.getByText('Your glucose data, on your own server.')).toBeVisible();
    await page.screenshot({ path: '__screenshots__/App.en.png' });
  });

  test('shows the Polish tagline', async () => {
    await renderIn('pl');
    await expect
      .element(page.getByText('Twoje dane o glukozie, na Twoim własnym serwerze.'))
      .toBeVisible();
    await page.screenshot({ path: '__screenshots__/App.pl.png' });
  });
});
