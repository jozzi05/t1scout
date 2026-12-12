#!/usr/bin/env sh
# Validates a Conventional Commits subject line: type(scope)!: description
# Usage: check-commit-msg.sh <file-with-message>   or   echo "msg" | check-commit-msg.sh -
set -eu
src="${1:--}"
if [ "$src" = "-" ]; then subject=$(head -n1); else subject=$(head -n1 "$src"); fi

# Git-generated subjects that are squashed away before merge.
case "$subject" in "fixup! "*|"squash! "*|"amend! "*) exit 0 ;; esac

types='build|chore|ci|docs|feat|fix|perf|refactor|revert|security|style|test'
if ! printf '%s\n' "$subject" | grep -Eq "^($types)(\([a-z0-9][a-z0-9/-]*\))?!?: [^ ].*$"; then
  cat >&2 <<MSG
✗ Commit/PR title is not a Conventional Commit:
    $subject
  Expected: <type>(<optional-scope>)!: <description>
  Types:    ${types}
  Example:  feat(api): add v1 entries endpoint
MSG
  exit 1
fi
if [ "${#subject}" -gt 72 ]; then
  echo "✗ Subject is ${#subject} chars; keep it at 72 or fewer." >&2
  exit 1
fi
