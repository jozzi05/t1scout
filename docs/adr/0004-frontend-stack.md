# ADR 0004: Frontend stack

- Status: accepted (2026-12-19, PR #73)
- Date: 2026-12-12 (revised 2026-12-19, 2026-12-24)

## Context

ADR 0001 settled on React + Vite + TypeScript for the UI, embedded in the binary as static assets, tested with
Vitest browser mode. This ADR picks the libraries around that core. Constraints: a single user with a handful of
screens, every string in English and Polish, a small team (so strong types and lint rules beat conventions),
and few dependencies to keep up to date.

The UI is for people with diabetes, including people with low vision, colour-vision deficiencies or who use a
screen reader. It shows values people act on. Accessibility is a requirement from the first screen, not a
later pass.

## Decision

The skeleton (`web/`) installs only what it uses today. The rest is decided here and added by the first
issue that needs it, so its first use is reviewed with it. Dependencies and tools are kept at their latest
stable version; an older one needs a written reason here.

| Concern | Choice | Installed now? | Why |
|---|---|---|---|
| Package manager | **pnpm** (pinned in `mise.toml`) | yes | Strict `node_modules` (no phantom dependencies), fast, lockfile supply-chain checks (new releases are only taken after a minimum age). |
| Language | **TypeScript 7, `strict`** plus `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes` | yes | Catches mistakes at compile time. See "TypeScript 7 and 6" below. |
| i18n | **i18next + react-i18next** | yes | Plurals, interpolation and locale-aware formatting built in; typed keys (`t('app.tagline')` is checked against `en.json`). One i18n instance per render via `createI18n(lng)`, passed through `<I18nextProvider>` only (no global instance), and `<html lang>` follows the active language. |
| Styling | **Tailwind CSS v4**, theme tokens only (`web/src/styles.css`) | yes | See "Theme and design tokens". No CSS-in-JS runtime. |
| Font | **Inter** (variable, self-hosted via `@fontsource-variable/inter`, SIL OFL 1.1) | yes | Legible at small sizes, Latin Extended for Polish; served from our binary, so no third-party requests. |
| Icons | **Lucide** via `lucide-react`, wrapped by catalog `Icon` | yes | ISC; inline SVG (no webfont, no third-party request, fits the CSP); `aria-hidden` by default; `currentColor`; named ESM imports tree-shake; one outline family sized with spacing tokens. Catalog components use `Icon` and do not style Lucide directly. Domain glyphs with no match (`TrendArrow`, `GlucoseValue` range marks) stay custom. |
| Lint | **ESLint** (typescript-eslint `strictTypeChecked`, react-hooks, react-refresh, **eslint-plugin-i18next**, **eslint-plugin-better-tailwindcss**, **eslint-plugin-jsx-a11y-x**) | yes | See below. |
| Format | **Prettier** | yes | Standard. ESLint runs with `eslint-config-prettier` so they don't argue. |
| Tests | **Vitest browser mode**, Playwright provider, headless Chromium; `vitest-browser-react`; **axe-core** | yes | Real browser layout, focus and accessibility tree. See "Testing". |
| Accessible primitives | **React Aria Components** | no: first catalog component | The base of every interactive component: unstyled, accessible behaviour (focus, keyboard, ARIA, screen reader announcements) that we style with tokens; Adobe-maintained; built-in i18n of its own strings incl. Polish. |
| Routing | **TanStack Router** (`@tanstack/react-router`) | yes | MIT; actively maintained with frequent stable releases (10 stable releases between 2026-09-16 and 2026-12-05, installed at `^1.171.0`). Type-safe code-based routes and search params (report ranges and filters live in the URL); file-free code routes fit our size and strict CSP. Initial JS delta vs `origin/staging` (`467.71 kB` min / `146.42 kB` gzip → `551.56 kB` min / `175.25 kB` gzip): `+83.85 kB` min / `+28.83 kB` gzip (includes `@tanstack/router-core`, `@tanstack/history`, `@tanstack/react-store`, `@tanstack/store` and eager fallbacks; SSR-only transitive packages `seroval`, `seroval-plugins`, `isbot` and `cookie-es` tree-shake out completely); CSS unchanged (`35.41 kB` / `6.96 kB` gzip); lazy route chunks `0.21–0.28 kB` gzip each. |
| Data fetching | **TanStack Query** | yes | Caching, refetch and loading/error states without effects; pairs with the mocked typed API client in page tests. |
| API client | **openapi-fetch** + **openapi-typescript** (dev) | yes | Typed same-origin HTTP client and generated `paths`/`components` types from `docs/api/openapi.json`; `openapi-react-query` is not used because it discards the HTTP status on errors. |
| Charts | **Apache ECharts** (`echarts`, tree-shaken via `echarts/core`, canvas renderer) | no: first chart (#192) | Added 2026-12-24 (#302). Zoom, pan, pinch and a range slider with an overview (dataZoom) are built in, set by configuration rather than our code. Apache-2.0; an Apache project with regular commits and many contributors. Passes the strict CSP when the tooltip uses our formatter (measured). About 190 kB gzip with the slider and `visualMap` (measured), so it is loaded only by the lazy route chunks that draw a chart, never the entry chunk. See "Charts" below and `docs/spikes/chart-library-comparison.md`. |

### TypeScript 7 and 6

Type checking (`tsc --noEmit` in `mise run lint:web`) runs **TypeScript 7** (installed as `@typescript/native`,
an alias of `typescript@7`). typescript-eslint still needs the TypeScript 6 compiler API: TypeScript 7.0 has no
API, 7.1's API is new, and typescript-eslint's support for it (`projectService.EXPERIMENTAL_backend`) is
experimental; its peer range is `typescript <6.1`. So the `typescript` package name points at
`@typescript/typescript6`, the compatibility package the TypeScript team publishes for exactly this
side-by-side setup, and is used only by typescript-eslint. Remove it, and make `typescript` the 7.x package
again, once a typescript-eslint release supports TypeScript 7 without an experimental flag.
`web/pnpm-workspace.yaml` also carries a scoped peer override (`openapi-typescript>typescript:peer`) because
`openapi-typescript` 7 declares `typescript ^5.x` while `typescript` here is the TypeScript 6 alias; remove
it once `openapi-typescript` supports TypeScript 6/7.

### Routing and React Aria bridge

Routes are registered in `web/src/app/router.tsx` using TanStack Router's code-based API (`createRootRoute`,
`createRoute`, `createRouter`) with `lazyRouteComponent` for per-page code splitting (no Vite codegen plugin,
clean under strict CSP). `AppLayout` (`web/src/app/AppLayout.tsx`) mounts React Aria's `RouterProvider` with
`useHref` as identity and a `navigate` bridge:

- Fragment links (`href` starting with `#`, such as the skip link `#main-content`) focus the target element
  directly without pushing a history entry, because React Aria's `RouterProvider` calls `preventDefault()` on
  same-origin links before invoking `navigate`.
- All other links delegate to `void router.navigate({ href })`. React Aria's second `routerOptions` argument is
  intentionally ignored because `RouterConfig` is not augmented and catalog `Link` does not expose
  `routerOptions`.
- React Aria's `RouterConfig.href` is intentionally **not** augmented: keeping `href: string` preserves
  `AppShellNavItem.href`, keeps `#main-content` valid, and keeps `web/src/components/` decoupled from the
  router. Shared route targets live in `web/src/app/links.ts` via `linkOptions(...)`.

### Theme and design tokens

`web/src/styles.css` is the only place that defines how the UI looks; **a restyle edits only that file.**
Tailwind's default palette and its radius, shadow, font, font-weight and text-size scales are cleared in
`@theme`, and only our tokens exist as utilities:

- **Colours by role:** `surface`, `surface-raised`, `on-surface`, `muted`, `border`, `focus-ring`,
  `primary`/`on-primary`, `secondary`/`on-secondary`, `accent`/`on-accent`, `danger`/`warning`/`success` with
  their `on-*`, glucose `glucose-urgent-low`, `glucose-low`, `glucose-in-range`, `glucose-high`,
  `glucose-urgent-high`, and `stale`.
- **Neutral scales, not component names:** radius `sm`/`md`/`lg`/`full`, shadow `sm`/`md`/`lg`, text size
  `sm`/`base`/`lg`/`xl`/`2xl`/`3xl` (each with its line height), weight `normal`/`medium`/`semibold`, font
  roles `body`/`heading`/`mono`. Components pick a step (`rounded-md`); a component never gets its own token.
- Breakpoints and the spacing scale are Tailwind's. All sizes are in `rem`, so they follow the browser's
  font size setting.

Colour themes:

- Each colour is `light-dark(<light>, <dark>)`. The page follows the system setting by default
  (`color-scheme: light dark`); `data-color-scheme="light|dark"` forces one for a subtree. The `dark:` variant
  follows the same rules but is rarely needed: dark mode is a token swap.
- **Another theme (high contrast, a colour-vision friendly set, …) is just another block of `--color-*`
  overrides**, selected by `data-theme="<name>"` or a media query; components don't change. The
  `prefers-contrast: more` block is the first example. How to add one: `web/src/components/README.md`.
- The base CSS respects `prefers-reduced-motion` (no animation or smooth scrolling), `forced-colors` (system
  colours for focus) and gives everything a visible `:focus-visible` outline in `focus-ring`.

Enforced, not just agreed:

- **Lint** (`eslint-plugin-better-tailwindcss` with our `styles.css` as its entry point): classes that don't
  exist in our theme (`bg-blue-500`, `rounded-3xl`, `text-4xl`, `shadow-2xl`) are errors, as are arbitrary
  values (`p-[7px]`, `bg-[#fff]`, `[color:red]`) and variable shorthands (`bg-(--x)`). Inline `style` and
  `dangerouslySetInnerHTML` are banned. Class maps not named `*Classes`, `*ClassNames` or `*ClassName` go unchecked.
  Each intended violation in `web/src/lint-fixtures/` has an `eslint-disable-next-line` for its rule.
  With `reportUnusedDisableDirectives: 'error'`, weakening a rule so it misses that violation fails lint.
  Real source and unsuppressed examples must lint cleanly.
- **Theme test** (`web/theme.test.js`): for the default theme and every override block, in light and dark,
  every colour stays in the sRGB gamut, every `on-*` pair and every text colour on `surface`/`surface-raised`
  meets **WCAG AA** contrast (4.5:1 text, 3:1 borders and focus ring), and the five glucose colours stay
  apart (OKLab distance ≥ 0.05) under simulated protan, deutan and tritan vision. Glucose ranges and status
  are still never shown by colour alone: always with text or a symbol.

### Icons

`Icon` owns size (`xs`/`sm` → `size-3`/`size-4`), sets `aria-hidden="true"` itself, uses `currentColor`, and
keeps a 2 px stroke at every size (stroke width set per size in `Icon.tsx`). Features pass `Icon` (or a catalog
component that uses it). Lint bans `lucide-react` imports outside `Icon.tsx`.

### Charts

Added 2026-12-24 (#302). Every chart uses Apache ECharts: one library, not a mix. The comparison and the
interaction measurements behind the choice are in `docs/spikes/chart-library-comparison.md`.

- **One thin wrapper, domain props.** Catalog chart components (for example the glucose chart) take typed domain
  data (readings, range, unit, thresholds), not ECharts options. Options are built only in the chart's catalog
  folder, by pure functions with unit tests, and lint bans `echarts` imports anywhere else (like `lucide-react`).
  The wrapper calls `init` on mount, `setOption` on change, `resize` from a `ResizeObserver` and `dispose` on
  unmount, and is safe under StrictMode's double mount. It registers only the charts and components in use with
  `echarts.use()`, with the canvas renderer.
- **Not in the first load.** ECharts is loaded only by the lazy route chunks that draw a chart, never by the
  entry chunk. The text summary and table do not wait for it.
- **Colours from theme tokens.** The canvas can't read CSS variables, so the wrapper resolves each token from the
  chart's own element (so `data-color-scheme` and `data-theme` apply) to an `rgba()` value; ECharts parsing
  `oklch()` or `color-mix()` itself is untested. It redraws when `data-color-scheme` or `data-theme` changes and
  on `matchMedia` changes for `prefers-color-scheme`, `prefers-contrast` and `forced-colors`. No colour literals
  in chart options.
- **Hidden from assistive technology.** The wrapper's container (ECharts' root, holding the canvas and the
  tooltip) is `aria-hidden` with nothing focusable inside, and the ECharts `aria` component is not used. The
  chart is backed by our text summary and data table, as the data graphics rules in
  `docs/process/review-frontend.md` require.
- **Range state and gestures.** The visible range lives in the URL: the wrapper applies it with
  `dispatchAction({ type: 'dataZoom' })` and writes `datazoom` events back, and data updates keep the window.
  The slider and drag gestures have no keyboard or screen reader access, so the same range controls (presets,
  earlier, later) are catalog buttons, which are also the single-pointer alternative to dragging.
- **Shape plus colour.** Marks differ by symbol as well as colour (▼ below, ● in range, ▲ above), at least
  10 CSS px, with strokes of at least 1.5 px. Treatment markers sit outside the glucose scale.
- **No reading hidden by thinning.** Dense views draw a line. Down-sampling, if any, uses `sampling: 'minmax'`,
  which keeps every local low and high; never `'lttb'` or `'average'`, so the plot always agrees with the table.
- **Our text, our units.** Axis labels and tooltip text come from our formatters only: i18next strings, `Intl`
  date formats in the active locale, and the glucose formatter for mg/dL and mmol/L. No ECharts locale or
  default label format is shown.
- **Reduced motion.** Under `prefers-reduced-motion` the wrapper sets `animation: false`,
  `animationDurationUpdate: 0` and `tooltip.transitionDuration: 0`, and follows changes to the setting. No effect
  series (ripples).
- **No inline styles, no HTML strings.** `tooltip.formatter` is always a function returning an element built with
  `textContent` and token classes; string templates and HTML strings are not used. ECharts' default tooltip
  content is HTML with `style` attributes, which the CSP blocks. The tooltip stays inside the chart's container.
  `toolbox` and the ECharts legend are not used: a legend is a catalog component.
- **Forced colours: known limitation.** The browser does not force canvas pixels. Under `forced-colors: active`
  the wrapper resolves system colours (`CanvasText`, `Canvas`, `GrayText`) instead of the tokens, and range is
  still told by shape. The text summary and data table follow forced colours natively.
- **Tests.** Option builders get unit tests (symbol per range, minimum sizes, no colour literals, sampling,
  reduced motion, forced colours). Component tests check behaviour only: the hidden container, summary and table
  against the fixture, range buttons and the URL, dispose on unmount. No canvas pixels are read. The CSP smoke
  test opens a chart with a tooltip shown.

### Accessibility

Target: **WCAG 2.2 AA**.

- Every interactive component is built on **React Aria Components** (keyboard, focus management, ARIA and
  screen reader announcements come from there); we only add token styling. No hand-rolled widgets.
- Lint: **eslint-plugin-jsx-a11y-x** (`strict`), the ESLint 10 compatible fork of `eslint-plugin-jsx-a11y`
  maintained by the eslint-community organisation (the original doesn't support ESLint 10 yet). Switch back
  if the original adds ESLint 10 support and the fork falls behind.
- Tests: every component and page test runs **axe-core** (`expectNoAxeViolations()` from `src/test/axe.ts`,
  WCAG 2.2 A/AA rules and best practices) in both browser setups, so contrast is also checked as rendered.
- Every page has a `main` landmark and one `h1`; `<html lang>` follows the language.

### Component catalog (design system first)

UI is assembled from a catalog of components; features never style elements themselves.

```
web/src/components/<Name>/
  <Name>.tsx          component: React Aria based, token utilities only, typed props, test ids
  <Name>.test.tsx     behaviour and accessibility tests for every state
  <Name>.catalog.tsx  its catalog entry: every state and variant
web/src/components/README.md   index of all components + token reference (read before writing UI)
```

The catalog page (`/dev/components`) renders every `*.catalog.tsx`. It exists only in development: the route is
registered behind `import.meta.env.DEV` and loaded with a lazy `import()`, so Vite drops it, and every catalog
module, from release builds. There is no flag to turn it on in a release.

### No hard-coded strings: enforced by lint

`i18next/no-literal-string` runs in `jsx-only` mode on `src/**/*.tsx` (tests excluded). It rejects JSX text,
string literals in JSX expressions, **and** string attributes such as `aria-label`, `title`, `alt` and
`placeholder`, on HTML and custom components alike; attributes that are never shown (`className`, `id`,
`role`, `type`, `href`, `data-testid`, …) are allowed. `src/lint-fixtures/Component.tsx` checks JSX text and
each visible attribute above. `src/i18n/locales.test.ts` fails when `pl` lacks a key of `en` (plural keys
compared by base key), a plural key lacks a category its language needs (`Intl.PluralRules`: Polish needs
`_one`, `_few`, `_many`, `_other`), or a value is empty.

Known gaps the rule does not catch, so reviews must: strings in `.ts` files (e.g. error messages, labels in
config objects), string constants declared outside JSX and then rendered (`const label = 'Close'`), default
values of props, and template literals in attributes (`` aria-label={`Close`} ``).

### Testing

- **Specs test behaviour, never styling.** They render (`renderWithProviders()` from `src/test/render.tsx`)
  and check content, roles and accessible names, keyboard and focus, interactions and states. No assertions on
  class names, computed styles, colours or sizes, and no screenshot comparison: visual regressions are checked
  separately. The token rules are static analysis (lint and theme test), not UI tests.
- **Elements are found by `data-testid`** (`page.getByTestId('app-heading')`), never by CSS selector, tag,
  text or role; accessibility is then asserted on the found element (`toHaveRole`, `toHaveAccessibleName`,
  `aria-*` state) plus `expectNoAxeViolations()`. Test ids are kebab-case, describe the thing, and live in the
  component itself. Lint bans DOM/CSS queries and role/text locators in specs, page objects and test helpers
  (see `src/lint-fixtures/fixture.test.tsx`, `src/lint-fixtures/fixture.po.ts` and `src/test/lint-fixture.ts`).
  Specs interact through page/component objects (`*.po.ts` extending `web/src/test/component-object.ts`); a
  simple spec may call `getByTestId` directly (amended 2026-12-20).
- **English only, never hard-coded:** specs render in English and take expected text from the English
  resource by key (`en('app.tagline')` from `src/test/render.tsx`), so editing a translation never breaks a
  spec. Polish is covered by the checks on the translation files.
- **Two browser setups:** every spec runs on desktop (1280×800, light) and on a narrow phone (320×640, dark)
  — revised 2026-12-20 from 390×844 to 320×640 (narrowest width for WCAG 1.4.10 reflow) rather than adding a
  third setup, to keep test runs and CI fast.
- **Screenshots are for review and debugging only.** `screenshot()` saves one per call to
  `web/test-results/screenshots/<setup>/`, and Vitest saves one of every failed test to
  `web/test-results/attachments/`. They are gitignored, never committed and never compared. CI uploads
  `web/test-results/` as an artifact when the `web` job fails.
- **One fixed image:** CI runs the web job in the Playwright image `mcr.microsoft.com/playwright:v<version>-noble`
  pinned by digest, with the same version as the installed `playwright` package; `mise run test:web:docker`
  runs the same image locally, so screenshots look the same everywhere. `web/playwright-image.test.js` keeps
  the two image references and the package version in step.

### Installable app (PWA)

Added 2026-12-23 (#224). A local Vite plugin (`web/pwa/plugin.ts`) emits the web app manifest and a
hand-written classic service worker (`dist/sw.js`, inlining `web/pwa/routes.js` and `web/pwa/sw-logic.js`)
at build time, and the icons are generated from SVG sources and committed (details in `docs/process/ui.md`).
There's no PWA dependency.

The service worker precaches the app shell only (`t1scout-shell-<VERSION>`), with no runtime caching:
`cache.put` is never used, and API responses, auth, `/socket.io`, `/pebble` and `/healthz` bypass the worker
and are never written to Cache Storage. `registerServiceWorker.ts` registers `/sw.js` with
`{ scope: '/', updateViaCache: 'none' }` in production secure contexts only.

The Content Security Policy now names `worker-src 'self'` and `manifest-src 'self'`. This changes nothing in
effect: both would otherwise fall back to `script-src` and `default-src`, which are `'self'`. Spelled out, they keep
service workers and the manifest same-origin even if `script-src` or `default-src` change later. Never add
`blob:` or `data:` to `worker-src`. The policy literal lives in `crates/t1scout/src/ui.rs` and is mirrored, in the
same directive order, in `crates/t1scout/tests/ui.rs` and `web/e2e/csp-smoke.test.js`.

## Alternatives considered

- **Other chart libraries (#302):** Recharts, visx, uPlot, Chart.js, Nivo and Observable Plot were compared.
  uPlot was smaller (27.5 kB gzip) and kept a higher frame rate on a throttled phone, but zoom, pan, the range
  slider and animations would all be our code. Recharts has no zoom or pan in a released version and was slowest
  in gestures. Observable Plot fails the CSP. Rejected for ECharts' built-in interaction; details in
  `docs/spikes/chart-library-comparison.md`.
- **`vite-plugin-pwa` / Workbox for the manifest and service worker:** the usual choice, but Workbox brings
  ~100+ transitive packages, its Vite 8 support is unverified, and we'd use none of its caching strategies.
  Rejected for a small local plugin and a hand-written worker.

- **Biome instead of ESLint + Prettier:** one fast tool, but no type-aware rules comparable to
  `strictTypeChecked` and no equivalent of the i18next literal-string rule. Rejected: the lint rules are the point.
- **Storybook for the catalog:** the standard tool, with docs and visual testing add-ons, but it is a second
  build system with a large dependency tree to keep current, its own config for Tailwind and i18n, and stories
  in its own format. Rejected: a dev-only route rendering `*.catalog.tsx` files gives us the catalog with the
  app's real providers and no extra toolchain. Revisit if the catalog needs docs or interaction tooling we'd
  otherwise build.
- **Screenshot comparison (`toMatchScreenshot` baselines):** catches visual regressions automatically, but
  pixel comparisons are flaky across font rendering and browser updates and turn every token change into a
  baseline update. Rejected for now; visual regressions are reviewed from the screenshots instead.
- **Default Tailwind scales with a "use tokens" convention:** less setup, but nothing stops `bg-blue-500` or
  `rounded-lg` from creeping in, and then a restyle means editing components. Rejected: cleared scales plus lint.
- **Component-named tokens (`rounded-card`, `shadow-dialog`):** read nicely, but every new component adds a
  token and the theme turns into a list of components. Rejected for neutral scales.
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
- **jsdom / happy-dom tests:** faster to start, but no real layout or accessibility tree, so weaker focus and
  axe checks.
- **Google Fonts / system fonts only:** a font CDN sends every visitor's IP to a third party; system fonts
  differ per platform and some lack good Polish glyphs. Self-hosting costs little: browsers download only
  the subsets a page uses (Latin 48 kB, Latin Extended 85 kB).
- **Heroicons (`@heroicons/react`):** MIT, inline SVG, `aria-hidden`, tree-shakeable from style paths.
  Rejected: outline set is 24 px only; last stable 2.2.0 (2024-11-18).
- **Keep hand-written SVGs:** no dependency, but every new mark is custom path data. Rejected for decorative
  UI icons; kept for CGM domain glyphs.
- **Icon webfont / SVG sprite sheet:** extra request or CSS, weaker CSP fit, unused glyphs harder to drop.
  Rejected.

## Consequences

- Node + pnpm are a development and build dependency; the release binary embeds the built assets only.
- `mise run test:web` needs Chromium's system libraries on the host (`playwright install-deps chromium`, which
  needs root). `mise run test:web:docker` needs only Docker.
- A restyle or a new theme is a change to `web/src/styles.css` alone, and the theme test checks its contrast.
- Router, Query and React Aria are added by the issues that first use them, not up front.
- `lucide-react` adds one runtime dependency, kept at latest stable; Dependabot updates it.
