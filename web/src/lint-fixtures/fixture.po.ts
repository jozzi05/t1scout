// ESLint fixtures only. Never imported.
import { expect } from 'vitest';
import { page } from 'vitest/browser';

export const root = page.getByTestId('app');
export const heading = root.getByTestId('app-heading');

// eslint-disable-next-line no-restricted-syntax -- fixture: class assertion in a page object
export const check = () => expect.element(heading).toHaveClass('bg-primary');
// eslint-disable-next-line no-restricted-syntax -- fixture: role locator in a page object
export const button = page.getByRole('button');
// eslint-disable-next-line no-restricted-syntax -- fixture: text locator in a page object
export const save = page.getByText('Save');
