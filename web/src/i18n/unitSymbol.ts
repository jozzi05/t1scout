/**
 * True when `symbol` appears in `text` with no letter immediately before or after it.
 * Digits and punctuation may sit next to the symbol, so `5g` and `1.2U` match, while
 * `gram` and `mg/dLx` do not. Glucose symbols pass `ignoreCase`; insulin and carb
 * symbols (`U`, `g`, `j.`) are matched case-sensitively.
 */
export function textContainsUnitSymbol(text: string, symbol: string, ignoreCase: boolean): boolean {
  const flags = ignoreCase ? 'iu' : 'u';
  // RegExp.escape is above the build target.
  const escaped = symbol.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&');
  const pattern = new RegExp(`(?<!\\p{L})${escaped}(?!\\p{L})`, flags);
  return pattern.test(text);
}
