---
name: review-ui
description: Review of frontend changes in t1scout (React, TypeScript, Vite, Vitest browser mode) - component-catalog-first rule, i18n (en + pl), glucose units, accessibility, component tests and screenshots. Run on every PR that touches web/, in addition to review-pr, review-architecture and review-security.
---

# Review: UI (React + TypeScript)

Run the checks yourself in the PR's worktree:

```bash
mise run lint:web   # lint + type check
mise run test:web   # Vitest browser-mode component and page tests, writes screenshots
```

Any failure is a blocker. Then open the screenshots and go through the checklist.

## Checklist

**Component catalog first** (docs/process/ui.md)
- [ ] Feature PRs only **assemble** catalog components. Any new styled element, layout primitive or
      visual pattern inside a page/feature is a finding: it belongs in the catalog, in its own PR.
- [ ] A PR that adds a catalog component contains only that: the component, its catalog entry showing
      every state (default, hover/focus, disabled, loading, empty, error, long text), its tests and screenshots.
- [ ] Before accepting a new component, check the catalog for one that already does it or could with a prop.
      Near-duplicates are a finding (see review-architecture).
- [ ] Components get data through props; they don't fetch. Pages use the typed API client in `web/src/api/`.

**i18n**
- [ ] No user-visible hard-coded strings, including `aria-label`, `title`, `alt`, placeholders and error messages.
- [ ] Every new key exists in **both** `en` and `pl`. Polish text is real Polish, not a copy of the English.
- [ ] Plurals and interpolation use the i18n library's features, not string concatenation.
- [ ] Dates and numbers are formatted with the user's locale.

**Glucose units and medical display**
- [ ] Glucose values go through the shared unit formatter (mg/dL ↔ mmol/L); no inline conversion or rounding.
- [ ] Units are always shown next to values. Stale data (no recent reading) is visibly marked as stale.
- [ ] Colours that signal low/high also have a non-colour cue (icon, text, position).

**Accessibility**
- [ ] Interactive elements are reachable and usable by keyboard, with a visible focus state.
- [ ] Inputs have labels; icon-only buttons have accessible names; headings are in order.
- [ ] Text contrast meets WCAG AA in light and dark themes.
- [ ] Tests query by role/label (as a user would), which also proves the accessible names exist.

**TypeScript and React**
- [ ] `strict` types: no `any`, no non-null `!` without a reason, no `@ts-ignore`.
- [ ] API types come from the typed client, not redeclared by hand.
- [ ] Effects are minimal; derived values are computed, not stored in state; no fetching in effects (use the query layer).
- [ ] No new global state library or abstraction over React without an ADR.

**Tests and screenshots** (AGENTS.md → Testing)
- [ ] Every component state in the catalog has a component test.
- [ ] Pages are tested against the mocked typed API client with fixture data, including loading, empty and error states.
- [ ] End-to-end (Playwright) tests are added only for API + UI integration paths, never for edge cases.
- [ ] The PR shows screenshots for changed UI: light/dark, English/Polish, mobile/desktop where relevant.
      Look at them: misaligned, clipped or overflowing text (especially longer Polish strings) is a finding.

## Output

```
## review-ui: <verdict>

Ran: mise run lint:web (<result>), mise run test:web (<result>)
Screenshots reviewed: <which>

Findings (most severe first):
1. [major] path:line - <problem>. Fix: <concrete suggestion>.
```

Severities and verdict as in review-pr: approve only with no blockers or majors.

## Example finding

> 1. [major] web/src/pages/Dashboard.tsx:41 - the "time in range" box is a hand-styled `<div>` with its own
> padding, border and colours. That's a new visual pattern inside a page. Fix: use the catalog's `StatTile`
> (it already supports a label, value and unit), or if it can't express this, open a ticket to extend
> `StatTile` and land that first.
