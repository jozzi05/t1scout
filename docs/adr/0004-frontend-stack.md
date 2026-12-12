# ADR 0004: Frontend stack

- Status: proposed
- Date: 2026-12-12

## Context

ADR 0001 settled on React + Vite + TypeScript for the UI, embedded in the binary as static assets, tested with
Vitest browser mode. This ADR picks the libraries around that core. Constraints: a single user with a handful of
screens, every string in English and Polish, accessibility as a requirement, agents doing most of the work
(so strong types and lint rules beat conventions), and few dependencies to keep up to date.

## Decision

The skeleton (`web/`) installs only what it uses today. The rest is decided here and added by the first
issue that needs it, so its first use is reviewed with it.

| Concern | Choice | Installed now? | Why |
|---|---|---|---|
| Package manager | **pnpm** (pinned in `mise.toml`) | yes | Strict `node_modules` (no phantom dependencies), fast, lockfile supply-chain checks. |
| Language | **TypeScript 6.0, `strict`** plus `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes` | yes | Catches the mistakes agents make. Pinned to `~6.0` because typescript-eslint doesn't support TS 7 yet (peer range `<6.1`). |
| i18n | **i18next + react-i18next** | yes | Plurals, interpolation and locale-aware formatting built in; typed keys (`t('app.tagline')` is checked against `en.json`). One i18n instance per render via `createI18n(lng)`, so tests render any language. |
| Styling | **Tailwind CSS v4** with design tokens in `@theme` (`web/src/styles.css`) | yes | Tokens are CSS variables, so a component uses `bg-surface`, never a raw colour, and dark mode is a token swap. No CSS-in-JS runtime. |
| Lint | **ESLint** (typescript-eslint `strictTypeChecked`, react-hooks, react-refresh, **eslint-plugin-i18next**) | yes | See below. |
| Format | **Prettier** | yes | Standard. ESLint runs with `eslint-config-prettier` so they don't argue. |
| Tests | **Vitest browser mode**, Playwright provider, headless Chromium; `vitest-browser-react` | yes | Real browser layout and focus behaviour, which component tests and screenshots need (jsdom can't screenshot). |
| Routing | **TanStack Router** | no: first page | Type-safe routes and search params (report ranges and filters live in the URL), file-free code routes are fine at our size. |
| Data fetching | **TanStack Query** | no: typed API client issue | Caching, refetch and loading/error states without effects; pairs with the mocked typed API client in page tests. |
| Accessible primitives | **React Aria Components** | no: first catalog component | Unstyled, accessible behaviour (focus, keyboard, ARIA) that we style with tokens; Adobe-maintained; built-in i18n of its own strings incl. Polish. |

### No hard-coded strings: enforced by lint

`i18next/no-literal-string` runs in `jsx-only` mode on `src/**/*.tsx` (tests excluded). It rejects JSX text
**and** string attributes such as `aria-label`, `title`, `alt` and `placeholder`; attributes that are never
shown (`className`, `id`, `role`, `type`, `href`, `data-testid`, …) are allowed. `web/eslint.config.test.js`
proves both sides, so loosening the rule fails a test. `src/i18n/locales.test.ts` fails when `en` and `pl`
don't have exactly the same keys or a value is empty.

### Screenshots

Component tests save screenshots with `page.screenshot()` next to the spec (`src/__screenshots__/`) and they
are committed, so reviewers see UI changes in the diff. They are not yet compared pixel by pixel
(`toMatchScreenshot`): font rendering differs between machines, so baselines only make sense once CI runs
the tests in one fixed image. Revisit when CI for the web is set up.

## Alternatives considered

- **Biome instead of ESLint + Prettier:** one fast tool, but no type-aware rules comparable to
  `strictTypeChecked` and no equivalent of the i18next literal-string rule. Rejected: the lint rules are the point.
- **React Router (v7):** mature, but route params and search params are typed less tightly than TanStack
  Router's, and its framework mode pulls toward server rendering we don't need.
- **Plain `fetch` + effects / SWR:** fewer dependencies, but loading/error/stale handling would be rewritten per
  page; SWR has a smaller feature set (mutations, invalidation) than TanStack Query.
- **CSS Modules / vanilla-extract:** fine, but tokens and dark mode are more wiring than Tailwind's `@theme`;
  CSS-in-JS runtimes (styled-components, Emotion) add runtime cost and are in maintenance decline.
- **Radix UI / shadcn/ui / Headless UI:** Radix is good but less complete on i18n and date/number fields;
  shadcn copies styled code into the repo (we want our own catalog); Headless UI has fewer components.
- **Lingui / FormatJS (react-intl):** solid, but Lingui needs a compile step and macros; react-intl's ICU
  messages are heavier than we need. i18next has the widest tooling, including the lint rule above.
- **jsdom / happy-dom tests:** faster to start, but no real layout, so no screenshots and weaker focus tests.
- **TypeScript 7 (native compiler):** faster type checks, but typescript-eslint can't use it yet. Move once it can.
- **eslint-plugin-jsx-a11y:** wanted, but it doesn't support ESLint 10 yet. Role/label queries in component
  tests cover accessible names meanwhile; add the plugin when it supports ESLint 10.

## Consequences

- Node + pnpm are a development and build dependency; the release binary embeds the built assets only.
- Running `mise run test:web` needs Chromium's system libraries (`playwright install-deps chromium`, which needs
  root). Contributors without them can run the tests in `mcr.microsoft.com/playwright:v<version>-noble`.
- Router, Query and React Aria are added by the issues that first use them, not up front.
