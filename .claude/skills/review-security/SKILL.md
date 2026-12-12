---
name: review-security
description: Security and privacy review of a t1scout pull request - secrets and health-data leakage, authentication and authorization on every endpoint, input handling, injection, SSRF, headers, audit logging, dependencies. Run on every PR.
---

# Review: security and privacy

t1scout stores people's diabetes data, and people make insulin decisions based on what it shows.
Treat confidentiality, integrity and availability of that data as correctness. Run this on **every** PR;
for PRs with no runtime code (docs, config) most items are quick "not applicable" checks, but the
leakage section always applies.

## Checklist

**1. Leakage (always)**
- [ ] No secrets anywhere in the diff: tokens, API secrets, keys, passwords, Mongo URIs, Cursor/GitHub tokens.
      gitleaks runs in hooks and CI, but read the diff anyway: it misses context-specific secrets.
- [ ] No real health data: fixtures, test data, screenshots, logs and PR text use generated data only.
- [ ] No real Nightscout site URLs, real names, emails or device serial numbers.
- [ ] Logs and errors never include secrets, tokens, request bodies with health data, or full query strings
      that can carry `?token=` / `?secret=`. Look at every new `tracing::` / `console.` call.

**2. Authentication and authorization**
- [ ] Every new or changed endpoint declares the permission it requires, and a test proves that a request
      without it is rejected (401/403) and one with it succeeds.
- [ ] Reads require authentication unless the endpoint is explicitly public by design (ADR 0003).
- [ ] Legacy secrets/tokens are compared in constant time; secrets and tokens are stored hashed, never plain.
- [ ] Tokens are scoped to the minimum needed; no new code path grants admin implicitly.
- [ ] Auth endpoints are rate limited; failures are audited without logging the submitted secret.
- [ ] Sessions/cookies: `HttpOnly`, `Secure`, `SameSite`; CSRF protection on cookie-authenticated writes.

**3. Input handling**
- [ ] All input is parsed into typed structures with explicit limits (sizes, counts, date ranges, string lengths).
      Bulk endpoints cap the number of items; query `count` is capped.
- [ ] SQL only through sqlx with bound parameters. No string-built SQL, including for sorting/filter fields
      (map Nightscout `find[...]` fields through an allow-list).
- [ ] JSON stored as-is (unknown Nightscout fields) is size-limited and never interpreted as code or queries.
- [ ] Paths derived from input are never used for file access without canonicalisation and an allow-list.

**4. Outbound requests (SSRF)**
- [ ] Any URL supplied by a user (Nightscout import, webhooks, push endpoints) is validated: http(s) only,
      resolved address is not loopback/link-local/private unless the user explicitly runs on a local network
      and the setting allows it; redirects re-checked; timeouts and response size limits set.
- [ ] Credentials for outbound requests (e.g. the old Nightscout token) are never logged and are discarded
      or stored encrypted after use, as the feature specifies.

**5. Web security**
- [ ] UI responses keep the security headers (CSP, `X-Content-Type-Options`, `Referrer-Policy`, `frame-ancestors`).
      New inline scripts/styles or third-party origins need a CSP change and a reason.
- [ ] No `dangerouslySetInnerHTML` or equivalent with data that isn't fully trusted.
- [ ] CORS is not widened beyond what clients need; no `*` with credentials.
- [ ] Realtime (socket.io) connections authenticate before receiving data.

**6. Audit log (ADR 0003)**
- [ ] Every write, sign-in (success and failure), token or settings change, and import creates an audit entry
      with actor, action, target and time - and without secrets or health values.

**7. Dependencies and supply chain**
- [ ] New dependencies are necessary (see review-architecture), maintained, license-compatible with AGPL-3.0,
      and pass `cargo-deny` / `pnpm audit`.
- [ ] No new install scripts, post-install hooks or downloads at build time without review.
- [ ] Workflow changes (maintainer-pushed) pin actions to full SHAs and keep `permissions` minimal.

**8. Failure modes**
- [ ] Errors returned to clients don't expose internals (stack traces, SQL, file paths).
- [ ] Expensive operations (imports, reports, large queries) can't be triggered unauthenticated or without limits.

Use OWASP ASVS chapter references in findings where helpful (e.g. "ASVS V5.3 output encoding").

## Output

Post one comment on the PR:

```
## review-security: <verdict>

Findings (most severe first):
1. [blocker] path:line - <problem>. Impact: <who can do what>. Fix: <concrete suggestion>.

Not applicable: <sections skipped and why>
```

Severities: **blocker** (exploitable, or leaks secrets/health data), **major** (missing control or test for one),
**minor** (defence-in-depth gaps), **nit**. Verdict **approve** only with no blockers or majors.

Any leaked secret is a blocker *and* an incident: stop, tell the maintainer, and rotate the secret before
anything else. Rewriting history is not enough once it has been pushed.

## Example finding

> 1. [blocker] crates/t1scout/src/migration/import.rs:88 - the Nightscout URL from the import form is fetched
> without address checks. Impact: any signed-in user can make the server request `http://169.254.169.254/` or
> internal services. Fix: resolve the host, reject loopback/link-local/private ranges unless
> `IMPORT_ALLOW_PRIVATE_NETWORKS` is set, re-check on redirects, and add tests for each rejected range.
