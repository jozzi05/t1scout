// The Playwright Docker image (CI's `web` job and scripts/test-web-docker.sh) must match the installed
// `playwright` package, or the browser it expects isn't in the image; and both places must use the very
// same image (tag and digest), so a local run renders like CI. Runs with `node --test`.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8');
const IMAGE = /mcr\.microsoft\.com\/playwright:v(\d+\.\d+\.\d+)-noble(@sha256:[0-9a-f]{64})?/g;
const FILES = ['../.github/workflows/ci.yml', '../scripts/test-web-docker.sh'];

const installed = /^ {2}playwright@(\d+\.\d+\.\d+):$/m.exec(read('pnpm-lock.yaml'))?.[1];
const images = (path) => [...read(path).matchAll(IMAGE)];

test('the lockfile pins a playwright version', () => {
  assert.match(installed ?? '', /^\d+\.\d+\.\d+$/);
});

for (const path of FILES) {
  test(`${path} uses a digest-pinned Playwright image of the installed version`, () => {
    const found = images(path);
    assert.ok(found.length > 0, 'no Playwright image found');
    for (const [image, version, digest] of found) {
      assert.equal(version, installed, image);
      assert.ok(digest, `${image} has no @sha256 digest`);
    }
  });
}

test('CI and the local Docker task use the same image', () => {
  const [ci, local] = FILES.map((path) => new Set(images(path).map(([image]) => image)));
  assert.deepEqual(ci, local);
});
