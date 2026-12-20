#!/usr/bin/env bash
# End-to-end Docker smoke test for Dockerfile, compose.yaml, and .dockerignore.
# Run: mise run test:docker
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
project="t1scout-smoke-$$"
max_image_bytes=30000000 # 30 MB
health_timeout_s=60
busybox_image="busybox:1.37.0-musl@sha256:ab3c17bffe320906cb217e1ef8d840a2c188a4a133b53216f6f10acb6360981d"

tmpdir=$(mktemp -d)
override="$tmpdir/compose.override.yaml"
ctx_image="t1scout-ctx-test-$$"

cleanup() {
  docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" down -v --remove-orphans >/dev/null 2>&1 || true
  docker image rm -f "$ctx_image" >/dev/null 2>&1 || true
  rm -rf "$tmpdir"
}
trap cleanup EXIT

cat > "$override" <<'EOF'
services:
  t1scout:
    ports: !override
      - "127.0.0.1::1337"
EOF

echo "==> Checking .dockerignore against a throwaway build context"
ctx_dir="$tmpdir/ctx"
mkdir -p "$ctx_dir/crates" "$ctx_dir/web/node_modules" "$ctx_dir/target" "$ctx_dir/.git"
cp "$repo/.dockerignore" "$ctx_dir/.dockerignore"
cp "$repo/Cargo.toml" "$ctx_dir/Cargo.toml"
cp "$repo/Cargo.lock" "$ctx_dir/Cargo.lock"
printf 'SECRET=1\n' > "$ctx_dir/.env"
printf 'SECRET=2\n' > "$ctx_dir/web/.env.local"
printf 'FAKE-PEM\n' > "$ctx_dir/x.pem"
printf 'FAKE-KEY\n' > "$ctx_dir/crates/secret.key"
printf 'FAKE-DB\n' > "$ctx_dir/crates/t1scout.sqlite"
printf 'dummy\n' > "$ctx_dir/target/dummy"
printf 'dummy\n' > "$ctx_dir/web/node_modules/dummy"
printf 'ref: refs/heads/main\n' > "$ctx_dir/.git/HEAD"

cat > "$tmpdir/Dockerfile.ctx" <<EOF
FROM ${busybox_image}
COPY . /ctx
RUN set -eu; \
    found=\$(find /ctx | sort); \
    echo "\$found"; \
    for bad in "/ctx/.env" "/ctx/web/.env.local" "/ctx/x.pem" "/ctx/crates/secret.key" "/ctx/crates/t1scout.sqlite" "/ctx/target" "/ctx/web/node_modules" "/ctx/.git"; do \
      if [ -e "\$bad" ]; then \
        echo "ERROR: excluded path entered build context: \$bad" >&2; \
        exit 1; \
      fi; \
    done; \
    test -f /ctx/Cargo.toml; \
    test -f /ctx/Cargo.lock
EOF

docker build -q -t "$ctx_image" -f "$tmpdir/Dockerfile.ctx" "$ctx_dir" >/dev/null
echo "  ✓ throwaway context excluded secrets, SQLite files, .git, target/, and web/node_modules/"

echo "==> Building and starting compose.yaml"
docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" up -d --build

cid=$(docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" ps -q t1scout)
if [[ -z "$cid" ]]; then
  echo "error: t1scout container did not start" >&2
  exit 1
fi

echo "==> Waiting up to ${health_timeout_s}s for container to become healthy"
deadline=$((SECONDS + health_timeout_s))
status=""
while (( SECONDS < deadline )); do
  status=$(docker inspect --format '{{.State.Health.Status}}' "$cid")
  if [[ "$status" == "healthy" ]]; then
    break
  fi
  if [[ "$status" == "unhealthy" ]]; then
    echo "error: container became unhealthy" >&2
    docker inspect --format '{{json .State.Health}}' "$cid" >&2
    docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" logs >&2
    exit 1
  fi
  sleep 1
done

if [[ "$status" != "healthy" ]]; then
  echo "error: timed out waiting for healthy status (last: '$status')" >&2
  docker inspect --format '{{json .State.Health}}' "$cid" >&2
  docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" logs >&2
  exit 1
fi
echo "  ✓ container is healthy"

# Verify healthcheck log has at least one check and all recorded exit codes are 0.
health_codes=$(docker inspect --format '{{range .State.Health.Log}}{{.ExitCode}} {{end}}' "$cid")
if [[ -z "${health_codes// /}" ]]; then
  echo "error: .State.Health.Log is empty" >&2
  exit 1
fi
for code in $health_codes; do
  if [[ "$code" != "0" ]]; then
    echo "error: non-zero healthcheck exit code in .State.Health.Log: $health_codes" >&2
    exit 1
  fi
done
echo "  ✓ .State.Health.Log exit codes: $health_codes"

host_port=$(docker compose -p "$project" -f "$repo/compose.yaml" -f "$override" port t1scout 1337)
if [[ -z "$host_port" ]]; then
  echo "error: could not determine published port" >&2
  exit 1
fi

echo "==> Checking HTTP endpoints on http://${host_port}"
health_body=$(curl -fsS "http://${host_port}/healthz")
if [[ "$health_body" != *'"status":"ok"'* ]]; then
  echo "error: unexpected /healthz body: $health_body" >&2
  exit 1
fi
echo "  ✓ GET /healthz -> $health_body"

ui_body=$(curl -fsS "http://${host_port}/")
if ! grep -qiE '<!doctype html|<html' <<< "$ui_body"; then
  echo "error: GET / did not return HTML" >&2
  exit 1
fi
echo "  ✓ GET / returned HTML UI"

echo "==> Checking container hardening via docker inspect"
user=$(docker inspect --format '{{.Config.User}}' "$cid")
if [[ "$user" != "65532:65532" && "$user" != "65532" ]]; then
  echo "error: expected non-root user 65532:65532, got '$user'" >&2
  exit 1
fi
echo "  ✓ Config.User = $user"

readonly_rootfs=$(docker inspect --format '{{.HostConfig.ReadonlyRootfs}}' "$cid")
if [[ "$readonly_rootfs" != "true" ]]; then
  echo "error: expected ReadonlyRootfs=true, got '$readonly_rootfs'" >&2
  exit 1
fi
echo "  ✓ HostConfig.ReadonlyRootfs = true"

cap_drop=$(docker inspect --format '{{json .HostConfig.CapDrop}}' "$cid")
if [[ "$cap_drop" != *'"ALL"'* ]]; then
  echo "error: expected CapDrop to contain ALL, got '$cap_drop'" >&2
  exit 1
fi
echo "  ✓ HostConfig.CapDrop = $cap_drop"

sec_opt=$(docker inspect --format '{{json .HostConfig.SecurityOpt}}' "$cid")
if [[ "$sec_opt" != *'no-new-privileges'* ]]; then
  echo "error: expected SecurityOpt to contain no-new-privileges, got '$sec_opt'" >&2
  exit 1
fi
echo "  ✓ HostConfig.SecurityOpt = $sec_opt"

echo "==> Checking image size and idle memory"
image_bytes=$(docker image inspect --format '{{.Size}}' t1scout:local)
image_mb=$(awk "BEGIN { printf \"%.2f\", ${image_bytes} / 1000000 }")
idle_mem=$(docker stats --no-stream --format '{{.MemUsage}}' "$cid")
echo "  image size: ${image_mb} MB (${image_bytes} bytes, limit ${max_image_bytes})"
echo "  idle memory: ${idle_mem}"

if (( image_bytes > max_image_bytes )); then
  echo "error: image size ${image_bytes} bytes exceeds 30 MB limit (${max_image_bytes})" >&2
  exit 1
fi
echo "  ✓ image size is under 30 MB"
