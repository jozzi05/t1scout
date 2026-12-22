#!/usr/bin/env bash
# Docker smoke test: build and start compose.yaml, then check the endpoints, hardening and image size.
# Run: mise run test:docker
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
project="t1scout-smoke-$$"
max_image_bytes=30000000 # 30 MB

# Throwaway keys for this run only, exported for Compose interpolation (never echoed: no `set -x` here).
key_vars=(T1SCOUT_PEPPER T1SCOUT_ENCRYPTION_KEY T1SCOUT_JWT_KEY)
key() { od -An -tx1 -N32 /dev/urandom | tr -d " \n"; }
for var in "${key_vars[@]}"; do
  value=$(key)
  [[ ${#value} -eq 64 ]] || { echo "error: cannot generate $var" >&2; exit 1; }
  printf -v "$var" "%s" "$value"
  export "${var?}"
done
unset value

tmpdir=$(mktemp -d)
override="$tmpdir/compose.override.yaml"
# An empty env file, so a repo-root .env never takes part.
: > "$tmpdir/empty.env"
compose() { docker compose -p "$project" --env-file "$tmpdir/empty.env" -f "$repo/compose.yaml" -f "$override" "$@"; }
cleanup() {
  compose down -v --remove-orphans >/dev/null 2>&1 || true
  rm -rf "$tmpdir"
}
trap cleanup EXIT
fail() {
  echo "error: $*" >&2
  compose logs >&2 || true
  exit 1
}

# Publish on a random loopback port so the test never clashes with a running instance.
cat > "$override" <<'EOF'
services:
  t1scout:
    ports: !override
      - "127.0.0.1::1337"
EOF

echo "==> Checking that compose.yaml requires the keys"
if (unset "${key_vars[@]}"; compose config -q) >/dev/null 2>&1; then
  fail "compose config succeeded without the key variables"
fi

echo "==> Building and starting compose.yaml"
compose up -d --build --wait --wait-timeout 60
cid=$(compose ps -q t1scout)
addr=$(compose port t1scout 1337)

echo "==> Checking HTTP endpoints on http://${addr}"
health=$(curl -fsS --retry 10 --retry-connrefused --retry-delay 1 "http://${addr}/healthz") || fail "GET /healthz failed"
[[ "$health" == *'"status":"ok"'* ]] || fail "unexpected /healthz body: $health"
ui=$(curl -fsS "http://${addr}/") || fail "GET / failed"
grep -qiE '<!doctype html|<html' <<< "$ui" || fail "GET / did not return the UI"

echo "==> Checking that no key appears in the logs"
logs=$(compose logs --no-color t1scout | tr "[:upper:]" "[:lower:]")
for var in "${key_vars[@]}"; do
  if [[ "$logs" == *"${!var}"* ]]; then
    # Not `fail`: it would print the logs, and with them the key.
    echo "error: a key value appears in compose logs" >&2
    exit 1
  fi
done

echo "==> Checking hardening"
expect() { # <docker inspect template> <expected substring>
  local got
  got=$(docker inspect --format "$1" "$cid")
  [[ "$got" == *"$2"* ]] || fail "$1 = '$got', expected '$2'"
}
expect '{{.Config.User}}' '65532'
expect '{{.HostConfig.ReadonlyRootfs}}' 'true'
expect '{{json .HostConfig.CapDrop}}' '"ALL"'
expect '{{json .HostConfig.SecurityOpt}}' 'no-new-privileges'

echo "==> Checking image size"
image_bytes=$(docker image inspect --format '{{.Size}}' t1scout:local)
echo "  image size: ${image_bytes} bytes; idle memory: $(docker stats --no-stream --format '{{.MemUsage}}' "$cid")"
(( image_bytes <= max_image_bytes )) || fail "image is larger than 30 MB"
echo "==> OK"
