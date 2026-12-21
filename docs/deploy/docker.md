# Deploying t1scout with Docker

t1scout ships as a single static binary with the web UI embedded, packaged in a minimal
`distroless/static` container image.

## Quick start with Docker Compose

Build and start t1scout locally:

```bash
docker compose up -d --build
```

Verify the container is running and serving the health endpoint:

```bash
docker compose ps
curl -fsS http://127.0.0.1:1337/healthz
```

By default `compose.yaml` publishes port `1337` on `127.0.0.1` only. For remote access, place a
TLS-terminating reverse proxy (such as Caddy, nginx, or Traefik) in front of `127.0.0.1:1337`
rather than exposing plain HTTP directly to the internet.

Stop the stack (keeping the data volume):

```bash
docker compose down
```

## Building and running without Compose

Build the image:

```bash
docker build -t t1scout:local .
```

Run it with the same hardening as `compose.yaml`:

```bash
docker run -d \
  --name t1scout \
  --read-only \
  --tmpfs /tmp:size=64m,mode=1777,noexec,nosuid \
  --cap-drop ALL \
  --security-opt no-new-privileges:true \
  -p 127.0.0.1:1337:1337 \
  -v t1scout-data:/data \
  --restart unless-stopped \
  t1scout:local
```

## Data volume and backups

All persistent state lives under `/data` (`T1SCOUT_DATA_DIR`): the SQLite database (`t1scout.sqlite`)
along with its WAL sidecar files (`t1scout.sqlite-wal`, `t1scout.sqlite-shm`) and, later, keys.

- **Named volume (recommended):** `compose.yaml` defines `t1scout-data:/data`. Docker initialises
  its ownership from the `/data` directory in the image (`65532:65532`).
- **Bind mount:** if you mount a host directory (`-v /srv/t1scout:/data`), ensure it is owned by
  the container's non-root user before starting:

  ```bash
  sudo chown 65532:65532 /srv/t1scout
  ```

- **Local filesystem required:** the data directory must reside on a local filesystem. SQLite WAL
  mode relies on shared memory (`-shm`) and does not work reliably over network filesystems (NFS,
  SMB).
- **Permissions:** directories and database files created by t1scout are owner-only (`0700` for
  directories, `0600` for files; SQLite applies the same mode to `-wal` and `-shm`). Existing paths
  keep their permissions.
- **Durability:** t1scout runs SQLite in WAL mode with `synchronous=NORMAL`, which can lose the
  last few committed transactions on a sudden OS crash or power loss but never corrupts the
  database.
- **Backups:** the distroless image has no `sqlite3` binary. Stop the container cleanly
  (`docker compose down` or `docker stop`, which checkpoints the WAL into `t1scout.sqlite`), then
  copy the volume.

## Environment variables

| Variable | Image default | Description |
|---|---|---|
| `T1SCOUT_BIND_ADDRESS` | `0.0.0.0` | Address the server binds to inside the container (`127.0.0.1` when running the binary directly outside Docker). |
| `T1SCOUT_PORT` | `1337` | TCP port the server listens on. |
| `T1SCOUT_DATA_DIR` | `/data` | Directory for persistent data. |
| `T1SCOUT_DATABASE_PATH` | `$T1SCOUT_DATA_DIR/t1scout.sqlite` | Override for the SQLite database file path. |
| `RUST_LOG` | `info` | `tracing_subscriber` filter (e.g. `info`, `t1scout=debug`). |

Run `t1scout --help` (in a container: `docker run --rm <image> --help`, the binary is the entrypoint) to list every setting with its environment variable name and corresponding CLI flag. Precedence is CLI flag > environment variable > default.

## Security and read-only root filesystem

- **Minimal base:** `gcr.io/distroless/static-debian13:nonroot` contains only CA certificates,
  `tzdata`, and `/etc/passwd` — no shell, package manager, or libc.
- **Non-root:** runs as uid/gid `65532:65532` (`nonroot`).
- **Read-only rootfs:** `compose.yaml` sets `read_only: true`, mounts `/tmp` as a small `noexec,nosuid`
  tmpfs (`64m`), drops all Linux capabilities (`cap_drop: [ALL]`), and enables `no-new-privileges:true`.
  Only `/data` is writable for persistent state.
- **Health checks:** the image has no `HEALTHCHECK` (distroless has no shell or `curl`). Let the
  orchestrator probe `GET /healthz` instead (e.g. a Kubernetes HTTP probe or your reverse proxy).
- **Checks:** `mise run lint:docker` lints the `Dockerfile` with hadolint; `mise run test:docker` builds the
  image, starts `compose.yaml` and checks `/healthz`, the UI, the hardening and the image size.

## Multi-architecture builds

The `Dockerfile` supports `linux/amd64` and `linux/arm64` via Buildx:

```bash
docker buildx build \
  --platform linux/amd64,linux/arm64 \
  -t t1scout:local \
  .
```

Notes on how multi-arch builds work:

- The `web` stage runs natively on `$BUILDPLATFORM` because its output (`web/dist`) is
  architecture-independent static assets.
- The `server` stage runs natively per `TARGETARCH` (using QEMU emulation for non-host
  architectures) and installs `musl-tools` (`musl-gcc`) so C dependencies such as `libsqlite3-sys`
  can compile cleanly against musl. True cross-compilation without QEMU would require a cross C
  toolchain such as `cargo-zigbuild`.

## Footprint

Measured on `linux/amd64` (target: `< 30 MB` image):

- **Image size:** 10.6 MB (10,567,744 bytes)
- **Idle memory:** 2.6 MiB (fresh start, no data)
