#!/usr/bin/env bash
# Checks that every entry in the secret-scan exclusion file has a "# reason: <text>" line directly above it.
# Usage: secret-scan-exclusions-check.sh [file]   (default: .trufflehog-exclude-paths in the repo root)
set -euo pipefail

file=${1:-"$(git rev-parse --show-toplevel)/.trufflehog-exclude-paths"}

awk '
  /^[[:space:]]*$/ { reason = 0; next }
  /^[[:space:]]*#[[:space:]]*reason:[[:space:]]*[^[:space:]]/ { reason = 1; next }
  /^[[:space:]]*#/ { reason = 0; next }
  {
    if (!reason) { printf "%s:%d: entry without a \"# reason: ...\" line above it: %s\n", FILENAME, NR, $0; bad = 1 }
    reason = 0
  }
  END { exit bad }
' "$file"
