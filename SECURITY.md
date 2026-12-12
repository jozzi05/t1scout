# Security policy

t1scout handles health data. We take security reports seriously.

## Reporting a vulnerability

**Do not open a public issue.** Use GitHub's private vulnerability reporting:
[Report a vulnerability](https://github.com/jozzi05/t1scout/security/advisories/new).

Please include what's affected, how to reproduce it, and the impact you expect.
We aim to acknowledge reports within 7 days.

## Supported versions

There are no releases yet. Once there are, only the latest release receives security fixes.

## How the repository protects itself

- Secret scanning runs at commit time (`gitleaks` git hook), at push time (pre-push hook),
  in CI, and on GitHub (push protection).
- Tests and fixtures use **generated data only**. Real glucose or treatment data must never be committed.
- Automation uses a bot account with write access to this repository only, without permission
  to change CI workflows or repository settings.
- Commits are signed. Dependencies are audited (`cargo-deny`, `pnpm audit`, Dependabot).
