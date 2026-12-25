import { leaves } from './plurals';

/**
 * Non-`common` keys whose English text may copy a `common.*` value, each with a one-line reason.
 * The duplicate test fails on an unused entry, a missing reason, or a key listed twice.
 */
export const commonDuplicateAllowlist: { key: string; reason: string }[] = [];

function isCommonKey(key: string): boolean {
  return key === 'common' || key.startsWith('common.');
}

/**
 * Problems when a non-`common` English string copies a `common.*` text.
 *
 * Comparison uses `value.trim()` so leading or trailing space cannot hide a copy.
 * Matching is case-sensitive on purpose: `"Save"` and `"save"` are different texts.
 * Two non-`common` keys may share a text. Allowlist entries suppress a matching
 * duplicate; an empty or whitespace reason, an unused entry, and a key listed twice
 * are reported.
 */
export function commonTextDuplicates(
  translation: unknown,
  allowlist: { key: string; reason: string }[],
): string[] {
  const flat = leaves(translation);
  const commonByText = new Map<string, string[]>();
  for (const [key, value] of flat) {
    if (!isCommonKey(key) || typeof value !== 'string') continue;
    const text = value.trim();
    const keys = commonByText.get(text) ?? [];
    keys.push(key);
    commonByText.set(text, keys);
  }

  const problems: string[] = [];
  const seen = new Set<string>();
  const allowed = new Set<string>();
  for (const { key, reason } of allowlist) {
    if (seen.has(key)) {
      problems.push(`allowlist ${key}: listed twice`);
    }
    seen.add(key);
    if (reason.trim() === '') {
      problems.push(`allowlist ${key}: missing reason`);
    }
    allowed.add(key);
  }

  const byKey = new Map(flat);
  for (const [key, value] of flat) {
    if (isCommonKey(key) || typeof value !== 'string' || allowed.has(key)) continue;
    const commonKeys = commonByText.get(value.trim());
    if (commonKeys) {
      problems.push(`${key} duplicates ${commonKeys.join(', ')} (${JSON.stringify(value)})`);
    }
  }

  for (const key of seen) {
    const value = byKey.get(key);
    const used = !isCommonKey(key) && typeof value === 'string' && commonByText.has(value.trim());
    if (!used) {
      problems.push(`allowlist ${key}: unused`);
    }
  }

  return problems.sort();
}
