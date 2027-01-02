# Deploying t1scout with Docker

t1scout ships as a single static binary with the web UI embedded, packaged in a minimal
`distroless/static` container image.

## Quick start with Docker Compose

t1scout needs three keys (see [Keys](#keys)). Create them once in a `.env` file next to `compose.yaml`
(gitignored; Compose reads it automatically). The snippet prints nothing, creates the file readable by you
only, adds only the keys that are missing (so re-running it never replaces a key), and stops if `openssl`
fails instead of writing an empty key:

```sh
(
  umask 077
  for var in T1SCOUT_PEPPER T1SCOUT_ENCRYPTION_KEY T1SCOUT_JWT_KEY; do
    grep -q "^$var=." .env 2>/dev/null && continue
    key=$(openssl rand -hex 32) || exit 1
    printf '%s=%s\n' "$var" "$key" >> .env
  done
  chmod 600 .env
)
```

A re-run also repairs a key line left empty (the later line wins). Back up `.env` separately from the
database (see [Keys](#keys)).

Build and start t1scout locally:

```bash
docker compose up -d --build
```

Without the keys, `docker compose` stops with `generate with openssl rand -hex 32` and names the missing
variable.

Verify the container is running and serving the health endpoint:

```bash
docker compose ps
curl -fsS http://127.0.0.1:1337/healthz
```

By default `compose.yaml` publishes port `1337` on `127.0.0.1` only. For remote access, place a
TLS-terminating reverse proxy (such as Caddy, nginx, or Traefik) in front of `127.0.0.1:1337`
rather than exposing plain HTTP directly to the internet. Behind such a proxy, every request seems to
come from the proxy; set `T1SCOUT_CLIENT_IP_SOURCE=RightmostXForwardedFor` so logs, the
failed-authentication audit entries (and later rate limits) see the real client address. Setting it is
safe only while the server is reachable solely through that proxy, as with the default `127.0.0.1`
publish: anyone who can reach t1scout directly can put any address in the header. The same holds for
the other header sources (`CfConnectingIp` behind Cloudflare, `XRealIp`, and so on). A request without
a valid header falls back to the TCP peer address. Without the setting, every failed authentication
attempt is recorded under the proxy's address.

The server closes a connection that has not sent a complete request head within 10 seconds, including
idle keep-alive connections. On `docker stop` it stops accepting, lets in-flight requests finish for up to
8 seconds (inside Docker's default 10-second stop timeout), then closes what is left. It accepts HTTP/1.1
and also HTTP/2 without TLS (prior knowledge); the reverse proxy decides what clients may use.

Stop the stack (keeping the data volume):

```bash
docker compose down
```

## Building and running without Compose

Build the image:

```bash
docker build -t t1scout:local .
```

Run it with the same hardening as `compose.yaml`, taking the keys from the `.env` file created in the
[quick start](#quick-start-with-docker-compose):

```bash
docker run -d \
  --name t1scout \
  --env-file .env \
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
along with its WAL sidecar files (`t1scout.sqlite-wal`, `t1scout.sqlite-shm`). The keys are not stored
there (see [Keys](#keys)). After a complete checkpoint, SQLite trims the WAL sidecar back to at most 64 MiB.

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
- **Durability:** t1scout runs SQLite in WAL mode with `synchronous=FULL`: every write is flushed
  to disk before the client gets its response, so an upload that was confirmed survives a sudden
  OS crash or power loss. This relies on the disk honouring flushes; a drive or virtual disk that
  ignores them can still lose recent writes.
- **Backups:** the distroless image has no `sqlite3` binary. Stop the container cleanly
  (`docker compose down` or `docker stop`, which checkpoints the WAL into `t1scout.sqlite`), then
  copy the volume. Back up `.env` **separately**, to a different place than the database backups
  (see [Keys](#keys)).
  The copies t1scout makes before an upgrade (see [Upgrades and going back](#upgrades-and-going-back)) are on
  the same disk, so they don't replace a backup.

## Upgrades and going back

A new version may change the database when it first starts. Before it does, t1scout copies the database, checks the
copy, and only then makes the changes. A start that changes nothing makes no copy.

- **Where:** next to the database, with the same file permissions, for example
  `t1scout.sqlite.before-upgrade-schema-20270102143205-20270210T081500.123Z`. The first number is the database's
  schema number (the last change applied to it), the second part is the UTC time of the copy. The log names the
  file: `copied the database before upgrading`.
- **Space:** the copy needs about as much free space as `t1scout.sqlite` and `t1scout.sqlite-wal` together. If it
  can't be made, for example because the disk is full, t1scout stops with a message and leaves the database as it was.
  Free some space and start again, or start the previous version. With no free space at all the message is
  `cannot open database …` instead, because SQLite can't create its sidecar files; the database is not changed then either.
- **Time:** on a large database or slow storage such as an SD card, copying can take minutes. The server answers
  requests only afterwards.
- **How many are kept:** after a successful upgrade, the copy just made and one older copy; older ones are removed. Plan
  for about three times the size of the database. You can delete copies yourself while the server is stopped.
- **Repeated failures:** a failed upgrade never removes a copy. It can leave the database half-upgraded; a retry then
  continues where it stopped and makes no new copy, and the error names the copy from before the upgrade. If
  the upgrade fails before changing anything, each attempt adds a copy (`restart: unless-stopped` makes Docker try
  again). Once there are five, t1scout stops before copying or changing anything and lists them.

Before you upgrade, keep a tag of the image you are running, because rebuilding replaces `t1scout:local`:

```sh
docker tag t1scout:local t1scout:previous
```

### Going back after a failed upgrade

The old version can't open a database that a newer version has changed, so restore the copy **and** start the
previous version together.

1. Stop the server: `docker compose stop`. This keeps the container's log, unlike `docker compose down`.
2. Find the right copy: the error in the log (`docker compose logs t1scout`) names the one with the database from before
   the upgrade. Without such an error, for example when a successful upgrade turned out to be wrong, take the most recent copy by the time in its name.
3. In the data directory (for the named volume, `docker volume inspect` shows the path), move the changed database away
   with its two sidecar files and put the copy in its place. Run this as root on the host (`sudo sh`), with your own
   directory and copy name in the `cd` and `copy=` lines:

   ```sh
   set -e
   cd /path/to/the/data/directory
   copy=t1scout.sqlite.before-upgrade-schema-…
   test -f "$copy"
   failed="failed-upgrade-$(date +%Y%m%dT%H%M%S)"
   mkdir "$failed"
   for f in t1scout.sqlite t1scout.sqlite-wal t1scout.sqlite-shm; do
     if [ -e "$f" ]; then mv "$f" "$failed/"; fi
   done
   cp "$copy" t1scout.sqlite
   chown 65532:65532 t1scout.sqlite
   chmod 600 t1scout.sqlite
   ```

   Never leave an old `-wal` or `-shm` file next to a restored database.
4. Start the **previous** version: `docker tag t1scout:previous t1scout:local`, then `docker compose up -d --no-build`.
5. When everything works, delete the `failed-upgrade-…` directory and the copies you no longer need.

Everything written after the copy is missing from the restored database: new readings and treatments are gone, and
documents deleted since then are back. Uploaders that already sent their data may not send it again. Keys are not in
the database and stay as they are. Follower apps keep syncing, unless the server's clock is now set earlier than the
last change in the copy.

## Keys

t1scout needs three independent 32-byte keys, kept outside the database so that a copy of the database
alone never exposes or authenticates credentials. They are read from environment variables only (a key
given as a command-line flag is refused, because command lines are visible to other processes); t1scout
never generates or stores them. Each value must be exactly 64 hex characters (`openssl rand -hex 32`);
an empty value counts as missing, and the three keys must all be different. If a key is missing or
invalid, t1scout names the variable (never the value) and exits before opening the database.

| Variable | Used for | Effect of changing it |
|---|---|---|
| `T1SCOUT_PEPPER` | Keyed hashes (HMAC-SHA256) of the stored API secret and of every token. | The stored API-secret hash and every token hash stop matching: every uploader and follower app fails until the secret is reset on the host (#162 `t1scout admin reset-secret`, or the steps in [Changing or recovering the API secret](#changing-or-recovering-the-api-secret) until then) and new tokens are issued to each device. For now t1scout cannot tell that the pepper changed: it starts without any message and every device just gets 401. Rotate it in a maintenance window. |
| `T1SCOUT_ENCRYPTION_KEY` | Encrypted copies of tokens that clients read back (`GET /api/v2/authorization/subjects`). | Those copies can't be decrypted any more; the affected tokens must be issued again. |
| `T1SCOUT_JWT_KEY` | Signing the JWTs t1scout issues. | Issued JWTs stop verifying; clients exchange their token for a new JWT and people sign in again. |

- **One at a time:** each key can be changed on its own; the others keep working. To change one, replace
  its line in `.env` with a new `openssl rand -hex 32` value and recreate the container
  (`docker compose up -d`).
- **Losing `.env` is the same as changing all three keys at once.** Back it up separately from the
  database: keeping keys and database backups apart means a stolen database backup cannot be used to
  authenticate.
- **Exposure:** environment values are visible to root and to the container user on the host (for
  example through `docker inspect` and `/proc/<pid>/environ`). Keep `.env` at mode `0600` and the
  Docker socket restricted. t1scout never logs the keys.

## API secret

Nightscout uploaders and followers that don't use tokens authenticate with the legacy API secret. t1scout
stores it on the first start that has `API_SECRET` or `API_SECRET_FILE` set while no secret is stored yet, and
logs `API secret stored from API_SECRET` (or `API_SECRET_FILE`). It stores only keyed hashes (HMAC-SHA256 with
`T1SCOUT_PEPPER`), never the secret itself. From then on the database is the source of truth: the variable is
not stored again, and a value that differs from the stored secret is ignored with a warning that points here.

- **Length:** a new secret needs at least 32 characters, for example `openssl rand -hex 24` (48 characters). A
  shorter one stops startup with an error naming the variable, and nothing is stored.
- **Prefer `API_SECRET_FILE`**, for example a Docker or Compose secret mounted at `/run/secrets/api_secret`
  (readable by the container user, `65532`). The file content is trimmed. Set one of the two, not both.
- **`API_SECRET` is used exactly as set, without trimming.** This differs from Nightscout, which trims
  environment values. Stray spaces or tabs around the value, or a carriage return from an `.env` file saved with
  Windows (CRLF) line endings, become part of the stored secret, and your apps (which send the hash of the
  trimmed secret) are then refused. Check the value before the first start, or use `API_SECRET_FILE`. Once the
  secret is stored, remove `API_SECRET` from the environment (t1scout warns while it is still set).
- **Command line:** `--api-secret` is refused (command lines are visible to other processes); a file path
  (`--api-secret-file`) is fine.
- **Clients** can present the secret only while the `api-secret.header` (or `api-secret.query`) legacy flag is
  on. These flags are not turned on automatically; t1scout logs a hint at startup when a secret is set and both
  are off.

### Changing or recovering the API secret

Use these steps for a typo in the first value, a leaked secret, or a changed or lost `T1SCOUT_PEPPER` (the stored
secret can't be matched any more). #162 adds `t1scout admin reset-secret`, which replaces these steps. Removing the old
secret by hand is **not** recorded in the audit log; storing the new one at the next start records a `secret_enable` entry.

1. Stop the server: `docker compose down` (this checkpoints the WAL into `t1scout.sqlite`).
2. Back up the data volume (see [Data volume and backups](#data-volume-and-backups)).
3. Delete the stored secret with the `sqlite3` CLI on the host, against the stopped database. For the named
   volume, find it with `docker volume ls` (Compose names it `<project>_t1scout-data`); with a bind mount, use the
   host directory:

   ```sh
   db="$(docker volume inspect --format '{{ .Mountpoint }}' <project>_t1scout-data)/t1scout.sqlite"
   sudo sqlite3 "$db" 'DELETE FROM api_secret;'
   sudo chown 65532:65532 "$db"*
   ```

4. Put the new secret (32+ characters) in `API_SECRET_FILE` or `API_SECRET` and start: `docker compose up -d`.
5. Check that the log has the line `API secret stored from …`: `docker compose logs t1scout | grep "API secret"`.
6. Enter the new secret in every uploader and follower app.

## Environment variables

| Variable | Image default | Description |
|---|---|---|
| `T1SCOUT_BIND_ADDRESS` | `0.0.0.0` | Address the server binds to inside the container (`127.0.0.1` when running the binary directly outside Docker). |
| `T1SCOUT_PORT` | `1337` | TCP port the server listens on. |
| `T1SCOUT_DATA_DIR` | `/data` | Directory for persistent data. |
| `T1SCOUT_DATABASE_PATH` | `$T1SCOUT_DATA_DIR/t1scout.sqlite` | Override for the SQLite database file path. |
| `T1SCOUT_CLIENT_IP_SOURCE` | `ConnectInfo` | Where the client IP comes from. `ConnectInfo` is the TCP peer. Behind a reverse proxy that is the only way to reach the server, use the header it sets, usually `RightmostXForwardedFor`; see [Quick start](#quick-start-with-docker-compose). Other values: `CfConnectingIp`, `CloudFrontViewerAddress`, `FlyClientIp`, `TrueClientIp`, `XEnvoyExternalAddress`, `XRealIp`. |
| `T1SCOUT_PEPPER` | none, required | Pepper: 64 hex characters. See [Keys](#keys). |
| `T1SCOUT_ENCRYPTION_KEY` | none, required | Encryption key: 64 hex characters. See [Keys](#keys). |
| `T1SCOUT_JWT_KEY` | none, required | JWT signing key: 64 hex characters. See [Keys](#keys). |
| `API_SECRET` | none | Legacy API secret, 32+ characters, used exactly as set: not trimmed, unlike Nightscout, so stray spaces or a CR become part of the secret. Read on the first start only; later the stored secret wins and a different value is ignored and logged. Environment only. See [API secret](#api-secret). |
| `API_SECRET_FILE` | none | File holding the API secret (trimmed); preferred over `API_SECRET`, not together with it. Same first-start rule. See [API secret](#api-secret). |
| `RUST_LOG` | `info` | `tracing_subscriber` filter (e.g. `info`, `t1scout=debug`). `socketioxide`, `engineioxide` and `tungstenite` stay at `info` for global or crate-level directives, because they log credentials; a directive naming one of their modules (e.g. `tungstenite::protocol=trace`) turns that logging back on. |

Run `t1scout --help` (in a container: `docker run --rm <image> --help`, the binary is the entrypoint) to list every setting with its environment variable name and corresponding CLI flag. Precedence is CLI flag > environment variable > default, except for the three keys and `API_SECRET`, which are read from the environment only (a value given on the command line is refused).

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
  image, checks that `compose.yaml` refuses to start without the keys, starts it with throwaway keys and checks
  `/healthz`, the UI, that no key appears in the logs, the hardening and the image size.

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
