#!/usr/bin/env bash
# Pre-commit secret scan (lefthook.yml). Warns only: it prints what TruffleHog finds and always exits 0.
#
# Why this glue exists: TruffleHog's git mode clones the repo and never sees staged changes, and its filesystem
# mode ignores --exclude-paths for files given as arguments. So the staged content is copied into a temp dir and
# TruffleHog walks that dir, with the repo's exclusion file applied to the repo-relative paths.
set -uo pipefail

root=$(git rev-parse --show-toplevel) || exit 0
exclude="$root/.trufflehog-exclude-paths"

if ! command -v trufflehog >/dev/null 2>&1; then
  echo "secret-scan: trufflehog not found, staged changes were NOT scanned. Run 'mise install'." >&2
  exit 0
fi

tmp=$(mktemp -d) || exit 0
trap 'rm -rf "$tmp"' EXIT

# Exactly what will be committed (the index), not the working tree. Deleted files have nothing to scan.
git diff --cached --name-only -z --diff-filter=ACMR | git checkout-index --prefix="$tmp/" --stdin -z
if [ -z "$(ls -A "$tmp")" ]; then
  exit 0
fi

args=(filesystem .
  --no-verification --no-update # offline: no verification calls, no update check
  "--results=verified,unknown,unverified" # report unverified matches too
  --fail --fail-on-scan-errors
  --log-level=-1)
if [ -f "$exclude" ]; then
  args+=(--exclude-paths="$exclude")
fi

(cd "$tmp" && trufflehog "${args[@]}")
status=$?

case "$status" in
  0) ;;
  183)
    cat >&2 <<'EOF'

secret-scan: WARNING: TruffleHog found possible secrets in the staged changes (listed above).
  The commit goes ahead. If a value is real, remove it and rotate it before you push.
  If it is a made-up test value, see "Secret scan" in CONTRIBUTING.md (exclusions need the maintainer's OK).
EOF
    ;;
  *) echo "secret-scan: TruffleHog failed (exit $status); staged changes may not be fully scanned." >&2 ;;
esac
exit 0
