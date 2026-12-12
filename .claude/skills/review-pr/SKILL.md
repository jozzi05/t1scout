---
name: review-pr
description: General review of a t1scout pull request - scope vs. issue, PR description quality, tests proving the acceptance criteria, docs, size. Run on every PR, together with review-architecture and review-security, plus review-rust / review-ui / review-api-compat when the PR touches those areas.
---

# Review: general PR quality

Every PR gets this review. It checks that the PR does what its issue asked, proves it, and leaves an accurate record.
It does not replace the specialised reviews; run those too (see "Which reviews to run").

## Inputs

- The PR: `gh pr view <n>`, `gh pr diff <n>`, and the checked-out branch (worktree) to run things.
- The linked issue: `gh issue view <issue>`. Its acceptance criteria are the contract.

## Which reviews to run

| PR touches | Run |
|---|---|
| Anything | `review-pr`, `review-architecture`, `review-security` |
| Rust code | + `review-rust` |
| Frontend code | + `review-ui` |
| API behaviour | + `review-api-compat` (once it exists) |

## Checklist

Each item is pass/fail. A fail is a finding.

**Scope**
- [ ] The PR closes exactly one issue (`Closes #n`) and implements what it asks: no less, no more.
- [ ] Nothing unrelated changed (drive-by refactors, formatting of untouched files, renamed things outside scope).
- [ ] Diff size is reviewable: roughly ≤ 400 changed lines excluding lockfiles, generated files and fixtures.
      Larger → ask for a split unless it's obviously indivisible.

**Description (it becomes the squash commit body on `staging`)**
- [ ] Title is a Conventional Commit and describes the change, not the activity ("add v1 entries endpoint", not "work on #12").
- [ ] Every template section is filled in and **true**: What, Why, How, Testing, Screenshots (UI), Security and privacy.
- [ ] "How" names the key decisions and rejected alternatives, so a reader a year from now understands *why*.
- [ ] Testing lists the commands actually run and their results. Compare against what you observe.

**Tests**
- [ ] Each acceptance criterion is proven by a test, or the PR states why it can't be (and that reason holds).
- [ ] Tests exercise behaviour, not implementation details; they would fail if the feature broke.
- [ ] Edge cases are covered at the cheapest level (unit/component), not with end-to-end tests.
- [ ] Run the tests yourself in the worktree. Don't trust the description.
- [ ] Test data is generated. No real health data, no real URLs or tokens.

**Docs**
- [ ] Behaviour changes are reflected in docs (`docs/api/`, user docs, `docs/architecture.md`, ADRs).
- [ ] New decisions with lasting consequences have an ADR.

**Hygiene**
- [ ] No commented-out code, stray debug output, TODOs without an issue number.
- [ ] Commits are signed and follow Conventional Commits (hooks enforce; check nothing slipped through).

## Output

Post one review comment on the PR (`gh pr comment <n> --body-file <file>`):

```
## review-pr: <verdict>

Findings (most severe first):
1. [blocker] path/to/file.rs:42 - <problem>. <why it matters>. Fix: <concrete suggestion>.
2. [minor] ...

Checked: <tests run and results>
```

Severities:
- **blocker**: wrong behaviour, missing acceptance criterion, false PR description, failing tests.
- **major**: missing tests for a criterion, scope creep, docs out of date.
- **minor**: clarity, naming, small gaps.
- **nit**: optional polish. Never block on nits.

Verdict: **approve** if there are no blockers or majors; otherwise **request changes**.

## Example finding

> 1. [major] crates/t1scout/src/http/v1/entries.rs - acceptance criterion "count is capped at 10000"
> has no test, and the PR's Testing section says "all criteria covered". Add a test requesting `count=20000`
> that asserts 10000 entries are returned, and correct the description.
