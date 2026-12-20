// ESLint fixtures only. Never imported. This path exercises the src/test/** rules.

// eslint-disable-next-line no-restricted-syntax -- fixture: style access in a test helper
export const classes = (node: HTMLElement) => node.className;
// eslint-disable-next-line no-restricted-syntax -- fixture: DOM query in a test helper
export const title = (node: HTMLElement) => node.querySelector('.title');
