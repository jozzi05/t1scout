#!/usr/bin/env bash
# Verifies that a .dockerignore file uses an allowlist shape:
#   1. First non-comment, non-blank rule is `*`.
#   2. Every required exclusion is present (secrets, keys, VCS metadata, build dirs).
#   3. Every re-exclusion appears after the last `!` re-include rule so no later `!` overrides it.
#
# Usage: scripts/check-dockerignore.sh [path/to/.dockerignore]
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
file="${1:-$repo/.dockerignore}"

if [[ ! -f "$file" ]]; then
  echo "error: .dockerignore not found: $file" >&2
  exit 1
fi

required_exclusions=(
  ".git"
  "**/target"
  "web/node_modules"
  "**/.env*"
  "**/*.pem"
  "**/*.key"
  "**/*.sqlite*"
  "**/*.db"
  "**/*.db-*"
)

rules=()
while IFS= read -r raw_line || [[ -n "$raw_line" ]]; do
  # Trim leading and trailing whitespace.
  line="${raw_line#"${raw_line%%[![:space:]]*}"}"
  line="${line%"${line##*[![:space:]]}"}"
  if [[ -z "$line" || "$line" == \#* ]]; then
    continue
  fi
  rules+=("$line")
done < "$file"

if [[ "${#rules[@]}" -eq 0 ]]; then
  echo "error: $file has no rules" >&2
  exit 1
fi

if [[ "${rules[0]}" != "*" ]]; then
  echo "error: first rule in $file must be '*' (allowlist style), got '${rules[0]}'" >&2
  exit 1
fi

last_include_idx=-1
for i in "${!rules[@]}"; do
  if [[ "${rules[$i]}" == !* ]]; then
    last_include_idx=$i
  fi
done

fail=0

# Every re-exclusion after the initial `*` must appear after the last `!` rule.
for i in "${!rules[@]}"; do
  if [[ "$i" -eq 0 ]]; then
    continue
  fi
  rule="${rules[$i]}"
  if [[ "$rule" != !* && "$i" -lt "$last_include_idx" ]]; then
    echo "error: re-exclusion '$rule' in $file appears before a '!' re-include rule" >&2
    fail=1
  fi
done

# Every required exclusion must be present and appear after the last `!` rule.
for req in "${required_exclusions[@]}"; do
  found_after=0
  for i in "${!rules[@]}"; do
    if [[ "${rules[$i]}" == "$req" && "$i" -gt "$last_include_idx" ]]; then
      found_after=1
      break
    fi
  done
  if [[ "$found_after" -eq 0 ]]; then
    echo "error: required exclusion '$req' missing (or not after last '!') in $file" >&2
    fail=1
  fi
done

exit "$fail"
