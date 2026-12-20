#!/usr/bin/env sh
# Tests for check-commit-msg.sh. Run: mise run test:tooling
set -u
here=$(dirname "$0")
fail=0

expect() { # expect <ok|reject> <message>
  if printf '%s\n' "$2" | "$here/check-commit-msg.sh" - 2>/dev/null; then got=ok; else got=reject; fi
  if [ "$got" = "$1" ]; then echo "  ✓ $1: $2"; else echo "  ✗ expected $1, got $got: $2"; fail=1; fi
}

expect ok     "feat(api): add v1 entries endpoint"
expect ok     "fix!: drop legacy pebble endpoint"
expect ok     "security(auth): rate limit sign-in"
expect ok     "docs: describe worktree layout"
expect ok     "feat(ui/chart): add target range band"
expect ok     "build(deps): bump serde from 1.0.1 to 1.0.2"
expect ok     "build(deps-dev): bump vitest from 3.0.1 to 3.0.2"
expect ok     "ci(deps): bump actions/checkout from 4.2.1 to 4.2.2"
expect ok     "build(deps): bump the cargo-minor-patch group with 3 updates"
expect ok     "fixup! feat: x"
expect reject "Added stuff"
expect reject "feat: "
expect reject "feat:missing space"
expect reject "Feat: capitalised type"
expect reject "feature: unknown type"
expect reject "feat(API): uppercase scope"
expect reject "feat: $(printf 'x%.0s' $(seq 1 80))"

# Body lines don't matter, only the subject.
tmp=$(mktemp)
printf 'chore: tidy\n\nAnything goes in the body.\nCo-Authored-By: Someone <a@b.c>\n' > "$tmp"
if "$here/check-commit-msg.sh" "$tmp" 2>/dev/null; then echo "  ✓ ok: multi-line message from file"; else echo "  ✗ multi-line message from file rejected"; fail=1; fi
rm -f "$tmp"

exit $fail
