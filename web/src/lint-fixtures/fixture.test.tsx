// ESLint fixtures only. Never imported or run by Vitest.
import { expect } from 'vitest';
import { page } from 'vitest/browser';

const node = document.documentElement;
const el = page.getByTestId('toggle');
await expect.element(el).toHaveRole('button');
await expect.element(el).toHaveAttribute('aria-pressed', 'true');
expect(node.scrollWidth).toBeLessThanOrEqual(node.clientWidth);

// eslint-disable-next-line no-restricted-syntax -- fixture: CSS query
node.querySelector('.title');
// eslint-disable-next-line no-restricted-syntax -- fixture: multiple matches
document.querySelectorAll('h1');
// eslint-disable-next-line no-restricted-syntax -- fixture: selector match
node.matches('.title');
// eslint-disable-next-line no-restricted-syntax -- fixture: role locator
page.getByRole('button');
// eslint-disable-next-line no-restricted-syntax -- fixture: text locator
page.getByText('Save');
// eslint-disable-next-line no-restricted-syntax -- fixture: label locator
page.getByLabelText('Name');
// eslint-disable-next-line no-restricted-syntax -- fixture: DOM locator
page.elementLocator(node);

// eslint-disable-next-line no-restricted-syntax -- fixture: class assertion
await expect.element(el).toHaveClass('bg-primary');
// eslint-disable-next-line no-restricted-syntax -- fixture: style assertion
await expect.element(el).toHaveStyle({ color: 'red' });
// eslint-disable-next-line no-restricted-syntax -- fixture: screenshot comparison
await expect.element(el).toMatchScreenshot();
// eslint-disable-next-line no-restricted-syntax -- fixture: snapshot
expect(el).toMatchSnapshot();
// eslint-disable-next-line no-restricted-syntax -- fixture: inline snapshot
expect(el).toMatchInlineSnapshot();
// eslint-disable-next-line no-restricted-syntax -- fixture: bare computed style
getComputedStyle(node);
// eslint-disable-next-line no-restricted-syntax -- fixture: window computed style
window.getComputedStyle(node);

// eslint-disable-next-line no-restricted-syntax -- fixture: class attribute assertion
await expect.element(el).toHaveAttribute('class', 'bg-primary');
// eslint-disable-next-line no-restricted-syntax -- fixture: style attribute assertion
await expect.element(el).toHaveAttribute('style', 'color: red');
// eslint-disable-next-line no-restricted-syntax -- fixture: static template assertion
await expect.element(el).toHaveAttribute(`class`, 'bg-primary');
// eslint-disable-next-line no-restricted-syntax -- fixture: read class
node.getAttribute('class');
// eslint-disable-next-line no-restricted-syntax -- fixture: read style template
node.getAttribute(`style`);
// eslint-disable-next-line no-restricted-syntax -- fixture: check class
node.hasAttribute('class');
// eslint-disable-next-line no-restricted-syntax -- fixture: check style template
node.hasAttribute(`style`);
// eslint-disable-next-line no-restricted-syntax -- fixture: class attribute node
node.getAttributeNode('class');
// eslint-disable-next-line no-restricted-syntax -- fixture: style template attribute node
node.getAttributeNode(`style`);

// eslint-disable-next-line no-restricted-syntax -- fixture: dot class name
export const name = node.className;
// eslint-disable-next-line no-restricted-syntax -- fixture: dot class list
export const list = node.classList;
// eslint-disable-next-line no-restricted-syntax -- fixture: dot style
export const inline = node.style;
// eslint-disable-next-line no-restricted-syntax -- fixture: computed class name
export const computedName = node['className'];
// eslint-disable-next-line no-restricted-syntax -- fixture: computed class list
export const computedList = node['classList'];
// eslint-disable-next-line no-restricted-syntax -- fixture: computed style property
export const computedInline = node['style'];

// eslint-disable-next-line no-restricted-syntax -- fixture: inline style in a spec
export const Styled = () => <div style={{ color: 'red' }} />;
