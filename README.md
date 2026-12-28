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

## Development philosophy

T1scout is being built with the future of software development in mind.

As a software engineer with nearly 15 years of professional experience and someone living with type 1 diabetes, I see an opportunity to combine first-hand understanding of the problem with modern engineering practices and AI-assisted development.

The project follows an AI-assisted, agent-driven development approach. AI agents are used to help implement features, write tests, improve documentation, refactor code and identify potential security issues. The goal is to make development and long-term maintenance more efficient, allowing a relatively small development effort to deliver improvements that would traditionally require a much larger team.

I believe AI agents will increasingly become capable of independently handling significant parts of the software development lifecycle. Projects should be designed with this evolution in mind, rather than treating AI as just another code-completion tool.

For T1scout, this means prioritizing:

- **AI-friendly architecture:** Clear separation of responsibilities, consistent conventions and well-defined interfaces that make the codebase easier for both humans and AI agents to understand.
- **Automated verification:** Comprehensive tests, API compatibility checks, linting and static analysis that allow automated changes to be validated continuously.
- **Security from the beginning:** Making security reviews, dependency analysis and vulnerability detection an integral part of the development workflow.
- **Agent-friendly documentation:** Keeping architectural decisions, development instructions and project conventions explicit and accessible to both human contributors and AI agents.
- **Human accountability:** AI agents can implement and propose changes, but project direction, architectural decisions, review and responsibility for accepted changes remain with the project maintainer.

The long-term vision is to create an open-source healthcare technology project that can evolve sustainably through collaboration between experienced developers and increasingly capable AI agents.

I hope this approach can eventually serve as an example of how AI-assisted development can help smaller open-source communities maintain, secure and improve software that people depend on.

## Status

See the [roadmap](docs/roadmap.md) and [GitHub issues](https://github.com/jozzi05/t1scout/issues).

## Development

```bash
mise run setup   # installs the pinned toolchain and the git hooks
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow and [docs/](docs/README.md) for everything else.

### Automated development contributions

T1scout uses a dedicated GitHub automation identity (`t1scout-bot`) for commits generated through its AI-assisted development workflow. Consequently, some development activity in the Git history is attributed to this automation account rather than the project maintainer's personal GitHub account.

The automation identity is used for development infrastructure and does not represent an independent project maintainer.

## License

[AGPL-3.0](LICENSE), the same license as Nightscout.
