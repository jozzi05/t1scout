#!/usr/bin/env bash
# Docker smoke test: build and start compose.yaml, then check the endpoints, hardening and image size.
# Run: mise run test:docker
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
project="t1scout-smoke-$$"
max_image_bytes=30000000 # 30 MB

tmpdir=$(mktemp -d)
override="$tmpdir/compose.override.yaml"
compose() { docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" "$@"; }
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

echo "==> Building and starting compose.yaml"
compose up -d --build --wait --wait-timeout 60
cid=$(compose ps -q t1scout)
addr=$(compose port t1scout 1337)

echo "==> Checking HTTP endpoints on http://${addr}"
health=$(curl -fsS --retry 10 --retry-connrefused --retry-delay 1 "http://${addr}/healthz") || fail "GET /healthz failed"
[[ "$health" == *'"status":"ok"'* ]] || fail "unexpected /healthz body: $health"
ui=$(curl -fsS "http://${addr}/") || fail "GET / failed"
grep -qiE '<!doctype html|<html' <<< "$ui" || fail "GET / did not return the UI"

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
