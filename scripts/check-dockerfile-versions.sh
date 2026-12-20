#!/usr/bin/env bash
# Verifies that Dockerfile toolchain versions (FROM tags for node/rust, ARG for pnpm)
# stay in sync with mise.toml and Cargo.toml.
# Run: mise run test:tooling
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
dockerfile="$repo/Dockerfile"
mise_toml="$repo/mise.toml"
cargo_toml="$repo/Cargo.toml"

extract_dockerfile_arg() {
  local name="$1"
  sed -nE "s/^ARG[[:space:]]+${name}=([^[:space:]]+)$/\1/p" "$dockerfile" | head -n 1
}

extract_dockerfile_from_version() {
  local image="$1"
  sed -nE "s/^FROM[[:space:]]+(--[^[:space:]]+[[:space:]]+)*${image}:([0-9]+(\.[0-9]+)*)([-@[:space:]].*)?$/\2/p" "$dockerfile" | head -n 1
}

extract_mise_tool() {
  local name="$1"
  sed -nE "s/^${name}[[:space:]]*=[[:space:]]*\"([^\"]+)\".*/\1/p" "$mise_toml" | head -n 1
}

extract_mise_rust() {
  sed -nE 's/^rust[[:space:]]*=[[:space:]]*\{[^}]*version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "$mise_toml" | head -n 1
}

extract_cargo_rust_version() {
  sed -nE 's/^rust-version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "$cargo_toml" | head -n 1
}

fail=0

assert_eq() {
  local label="$1" got="$2" want="$3"
  if [[ -n "$got" && "$got" == "$want" ]]; then
    echo "  ✓ $label ($got)"
  else
    echo "  ✗ $label: Dockerfile has '${got}', expected '${want}'" >&2
    fail=1
  fi
}

df_node=$(extract_dockerfile_from_version node)
df_pnpm=$(extract_dockerfile_arg PNPM_VERSION)
df_rust=$(extract_dockerfile_from_version rust)

mise_node=$(extract_mise_tool node)
mise_pnpm=$(extract_mise_tool pnpm)
mise_rust=$(extract_mise_rust)
cargo_rust=$(extract_cargo_rust_version)

assert_eq "node FROM tag matches mise.toml" "$df_node" "$mise_node"
assert_eq "PNPM_VERSION ARG matches mise.toml" "$df_pnpm" "$mise_pnpm"
assert_eq "rust FROM tag matches mise.toml" "$df_rust" "$mise_rust"
assert_eq "rust FROM tag matches Cargo.toml rust-version" "$df_rust" "$cargo_rust"

exit "$fail"
