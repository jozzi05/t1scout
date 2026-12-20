#!/usr/bin/env sh
# Second secret scan over every commit about to be pushed.
# Reads git's pre-push ref lines on stdin. Fails closed if mise is missing.
set -e

MISE="${MISE:-$(command -v mise || echo "$HOME/.local/bin/mise")}"
if [ ! -x "$MISE" ]; then
  echo "✗ mise not found; cannot run 'gitleaks'. Install mise and run 'mise run setup'." >&2
  exit 1
fi

zero=0000000000000000000000000000000000000000
while read -r _local_ref local_sha _remote_ref remote_sha; do
  [ "$local_sha" = "$zero" ] && continue          # branch deletion
  if [ "$remote_sha" = "$zero" ]; then
    range="$local_sha --not --remotes=origin"      # new branch: commits not yet on origin
  else
    range="$remote_sha..$local_sha"
  fi
  "$MISE" exec -- gitleaks git --log-opts="$range" --redact --no-banner
done
