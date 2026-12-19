/**
 * Consistency checks for translation resources, aware of i18next plural keys: `items_one`, `items_few`,
 * `items_ordinal_two`, … (https://www.i18next.com/translation-function/plurals). A plural key exists once
 * per CLDR category of its language, so Polish has `_few` and `_many` where English has none; comparing raw
 * keys between languages would be wrong.
 */

const CATEGORIES = ['zero', 'one', 'two', 'few', 'many', 'other'] as const;
const PLURAL_SUFFIX = new RegExp(`^(.+?)_(ordinal_)?(${CATEGORIES.join('|')})$`);

/** All leaves of a nested translation object as `[dotted.key, value]`, e.g. `['app.tagline', '…']`. */
export function leaves(value: unknown, prefix = ''): [string, unknown][] {
  if (typeof value !== 'object' || value === null) return [[prefix, value]];
  return Object.entries(value).flatMap(([key, child]) =>
    leaves(child, prefix ? `${prefix}.${key}` : key),
  );
}

interface PluralForm {
  base: string;
  type: Intl.PluralRuleType;
  category: string;
}

function pluralForm(key: string): PluralForm | undefined {
  const match = PLURAL_SUFFIX.exec(key);
  if (!match?.[1] || !match[3]) return undefined;
  return { base: match[1], type: match[2] ? 'ordinal' : 'cardinal', category: match[3] };
}

/** Keys with plural suffixes collapsed to their base key (`items_one`, `items_other` → `items`). */
export function baseKeys(translation: unknown): string[] {
  const keys = leaves(translation).map(([key]) => pluralForm(key)?.base ?? key);
  return [...new Set(keys)].sort();
}

/**
 * Problems with the plural keys of one language: a missing CLDR category, or a category the language
 * doesn't have (`_zero` is always allowed: i18next uses it for a count of 0 in any language).
 */
export function pluralProblems(lng: string, translation: unknown): string[] {
  const found = new Map<string, Set<string>>();
  for (const [key] of leaves(translation)) {
    const form = pluralForm(key);
    if (!form) continue;
    const id = `${form.type}:${form.base}`;
    found.set(id, (found.get(id) ?? new Set()).add(form.category));
  }
  const problems: string[] = [];
  for (const [id, categories] of found) {
    const [type, base] = id.split(/:(.*)/s) as [Intl.PluralRuleType, string];
    const required = new Intl.PluralRules(lng, { type }).resolvedOptions().pluralCategories;
    const suffix = type === 'ordinal' ? '_ordinal_' : '_';
    for (const category of required) {
      if (!categories.has(category)) problems.push(`${lng}: missing ${base}${suffix}${category}`);
    }
    for (const category of categories) {
      if (category !== 'zero' && !(required as string[]).includes(category)) {
        problems.push(`${lng}: unexpected ${base}${suffix}${category}`);
      }
    }
  }
  return problems.sort();
}
