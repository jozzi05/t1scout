// Unit tests for `findArbitraryClasses` in `e2e/css-arbitrary.js`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { findArbitraryClasses } from './e2e/css-arbitrary.js';

test('flags arbitrary value class .p-\\[7px\\]', () => {
  assert.deepEqual(findArbitraryClasses('.p-\\[7px\\]{padding:7px}'), ['.p-\\[7px\\]']);
});

test('flags arbitrary property class .\\[color\\:red\\]', () => {
  assert.deepEqual(findArbitraryClasses('.\\[color\\:red\\]{color:red}'), ['.\\[color\\:red\\]']);
});

test('flags variable shorthand class .bg-\\(--x\\)', () => {
  assert.deepEqual(findArbitraryClasses('.bg-\\(--x\\){background-color:var(--x)}'), [
    '.bg-\\(--x\\)',
  ]);
});

test('flags bracket variant class .data-\\[pressed\\]\\:bg-primary', () => {
  assert.deepEqual(
    findArbitraryClasses('.data-\\[pressed\\]\\:bg-primary[data-pressed]{background:red}'),
    ['.data-\\[pressed\\]\\:bg-primary'],
  );
});

test('flags arbitrary class nested inside @media', () => {
  assert.deepEqual(findArbitraryClasses('@media(width>=40rem){.p-\\[7px\\]{padding:7px}}'), [
    '.p-\\[7px\\]',
  ]);
});

test('flags arbitrary class nested inside @supports', () => {
  assert.deepEqual(findArbitraryClasses('@supports(color:red){.\\[color\\:red\\]{color:red}}'), [
    '.\\[color\\:red\\]',
  ]);
});

test('deduplicates repeated arbitrary classes', () => {
  assert.deepEqual(
    findArbitraryClasses('.p-\\[7px\\]{padding:7px}.p-\\[7px\\]:hover{padding:7px}'),
    ['.p-\\[7px\\]'],
  );
});

test('ignores bare data-attribute variant .data-pressed\\:bg-primary', () => {
  assert.deepEqual(
    findArbitraryClasses('.data-pressed\\:bg-primary[data-pressed]{background:red}'),
    [],
  );
});

test('ignores native aria variant .aria-selected\\:x', () => {
  assert.deepEqual(findArbitraryClasses('.aria-selected\\:x[aria-selected="true"]{color:red}'), []);
});

test('ignores group-hover variant .group-hover\\:x', () => {
  assert.deepEqual(
    findArbitraryClasses('.group-hover\\:x:is(:where(.group):hover *){color:red}'),
    [],
  );
});

test('ignores escaped fraction class .w-1\\/2', () => {
  assert.deepEqual(findArbitraryClasses('.w-1\\/2{width:50%}'), []);
});

test('ignores escaped decimal class .p-0\\.5', () => {
  assert.deepEqual(findArbitraryClasses('.p-0\\.5{padding:0.125rem}'), []);
});

test('ignores clean selector inside nested @media{@layer{...}}', () => {
  assert.deepEqual(
    findArbitraryClasses('@media(width>=40rem){@layer utilities{.p-4{padding:1rem}}}'),
    [],
  );
});
