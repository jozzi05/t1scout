// ESLint fixtures only. Never imported or run by Vitest.
import { describe, expect, it, test } from 'vitest';

const fakeCatalog = { states: [] as { id: string }[] };
const cases = [1, 2];
const flag: boolean = Math.random() > 0.5;

function FixtureInput({
  validate,
  label,
}: {
  validate?: (value: string) => string | null;
  label?: string;
}) {
  return (
    <input
      aria-label={label}
      data-testid="fixture-input"
      onChange={(event) => validate?.(event.target.value)}
    />
  );
}

// eslint-disable-next-line no-restricted-syntax -- fixture: catalog states access
export const stateCount = fakeCatalog.states.length;

export function labelFor(id: string): string {
  // eslint-disable-next-line no-restricted-syntax -- fixture: module-level switch helper
  switch (id) {
    case 'a':
      return 'A';
    default:
      return 'B';
  }
}

describe('spec structure fixture', () => {
  test('flags if inside a test', () => {
    // eslint-disable-next-line no-restricted-syntax -- fixture: if in a test
    if (flag) {
      return;
    }
  });

  test('flags ternary in a test body', () => {
    // eslint-disable-next-line no-restricted-syntax -- fixture: ternary in a test body
    const label = flag ? 'a' : 'b';
    expect(label).toBe('a');
  });

  test('flags for...of inside a test', () => {
    // eslint-disable-next-line no-restricted-syntax -- fixture: for...of inside a test
    for (const item of cases) {
      expect(item).toBeGreaterThan(0);
    }
  });

  for (const item of cases) {
    // eslint-disable-next-line no-restricted-syntax -- fixture: for...of wrapping test()
    test(`looped ${String(item)}`, () => {
      expect(item).toBeGreaterThan(0);
    });
  }

  cases.forEach((item) => {
    // eslint-disable-next-line no-restricted-syntax -- fixture: forEach wrapping it()
    it(`forEach ${String(item)}`, () => {
      expect(item).toBeGreaterThan(0);
    });
  });

  // eslint-disable-next-line no-restricted-syntax -- fixture: test.each with identifier
  test.each(cases)('non-literal table %s', (item) => {
    expect(item).toBeGreaterThan(0);
  });

  test('flags raw button in a component spec', () => {
    // eslint-disable-next-line no-restricted-syntax -- fixture: raw button
    const node = <button type="button" data-testid="raw-button" />;
    expect(node).toBeDefined();
  });

  test('flags raw heading in a component spec', () => {
    // eslint-disable-next-line no-restricted-syntax -- fixture: raw typography
    const node = <h2 data-testid="raw-heading">{'Fixture heading'}</h2>;
    expect(node).toBeDefined();
  });

  test('allows ternary in JSX prop callback, conditional spread in JSX spread, and non-test map', () => {
    const labels = cases.map((item) => `item-${String(item)}`);
    const node = (
      <FixtureInput
        validate={(value) => (value === 'bad' ? 'error' : null)}
        {...(flag ? { label: labels[0] } : {})}
      />
    );
    expect(node).toBeDefined();
  });

  test.each([1, 2])('allows inline literal table %s', (item) => {
    expect(item).toBeGreaterThan(0);
  });
});
