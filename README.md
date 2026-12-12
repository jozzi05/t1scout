# t1scout

> [!WARNING]
> **Early development. Not ready for use.** Do not use t1scout to make treatment or dosing decisions.
> There are no releases yet. Until there are, keep using Nightscout.

**t1scout** (type 1 diabetes + Night**scout**) aims to be a modern, secure drop-in replacement for
[Nightscout](https://github.com/nightscout/cgm-remote-monitor). It keeps the same API so your uploaders
and follower apps (xDrip+, AAPS, Loop, Trio, Juggluco, Nightguard, …) work by changing one URL.

## Goals

- **Drop-in compatible API.** Nightscout API v3 in full, plus the v1/v2 endpoints that real clients use.
  Compatibility is proven by running the same requests against real Nightscout and t1scout in CI.
- **Secure by default.** Passkeys and one-click GitHub sign-in, scoped and revocable device tokens,
  an audit log of every change. The legacy `API_SECRET` still works but is discouraged.
- **Easy to self-host.** One small binary or Docker image, SQLite storage, low memory use.
  A guided setup imports everything from your existing Nightscout.
- **Better reports.** A new UI with more detailed analysis, in English and Polish to start
  (adding a language is a translation-only job).

## Status

See the [roadmap](docs/roadmap.md) and [GitHub issues](https://github.com/jozzi05/t1scout/issues).

## Development

```bash
mise run setup   # installs the pinned toolchain and the git hooks
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow and [docs/](docs/README.md) for everything else.

## License

[AGPL-3.0](LICENSE), the same license as Nightscout.
