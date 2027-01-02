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
| Charts | **uPlot** (`uplot`, canvas) | no: first chart (#192) | Added 2026-12-24 (#302). A small, fast time-series plotter: about 27.5 kB gzip with our gesture and slider code and styles (measured), loaded only by the lazy route chunks that draw a chart, never the entry chunk. On a 4× throttled phone profile it held 60 fps while panning (0 dropped frames in a one-second pan, 7 in a pinch) where ECharts dropped 26 and 42 (about 34 and 18 fps). MIT; no runtime dependencies. One maintainer and no release since 1.6.32 (2025-03), though commits continue: small enough to fork if it stops. Passes the strict CSP (measured). Zoom, pan, pinch and the overview slider are our code, adapted from uPlot's demos (see "Charts" below and `docs/spikes/chart-library-comparison.md`). |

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
- **Shared scales:** radius `sm`/`md`/`lg`/`full`, shadow `sm`/`md`/`lg`, text size
  `sm`/`base`/`lg`/`xl`/`2xl`/`3xl` (each with its line height), weight `normal`/`medium`/`semibold`, font
  roles `body`/`heading`/`mono`. The `sm` and `lg` radius steps derive from one base value, `--corner-md`.
- **Component variables** on top of the shared scales: see below.
- Breakpoints and the spacing scale are Tailwind's. All sizes are in `rem`, so they follow the browser's
  font size setting.

Component variables (added 2027-01-02, #514; before that, a component never got its own token):

- A short second layer, `--<component>-<property>` (`--button-radius`, `--card-shadow`), used as `rounded-button`
  or `shadow-card`. Each defaults to today's shared value, so **one variable restyles one kind of component
  everywhere** and the others stay as they are. This makes themes with a different shape possible, and later lets
  people adjust the UI to their needs (larger buttons, heavier outlines).
- Only what a theme would reasonably change: radius, border width, shadow, control height and padding. The list,
  with a reason for each, is in `web/src/components/README.md` ("Component variables"). Only the component that owns
  a variable uses it; everything else uses the shared scales.
- **No component colours.** Every colour a component draws belongs to a role pair whose contrast the theme test
  checks. If a component ever needs its own, it is named `--color-<component>-<part>`, defaults to a role, and its
  pairs join the theme test in the same change.
- **A variable that refers to another one must resolve where `data-theme` is set.** A `var()` inside a custom
  property is resolved on the element that declares it, so a plain `@theme { --radius-button: var(--radius-md) }`
  would be fixed on `:root` and a theme on a subtree could never change it. Therefore `@theme` holds raw values
  only, all references sit in one rule for `:where(:root, [data-theme])` (specificity 0: any theme block wins), and
  `@theme inline` maps them to utilities.

Themes:

- Each colour is `light-dark(<light>, <dark>)`. The page follows the system setting by default
  (`color-scheme: light dark`); `data-color-scheme="light|dark"` forces one for a subtree. The `dark:` variant
  follows the same rules but is rarely needed: dark mode is a token swap.
- **Another theme (high contrast, a colour-vision friendly set, …) is just another block of CSS variables**
  (`--color-*`, `--corner-*`, `--elevation-*`, component variables), selected by
  `data-theme="<name>"` or a media query; components don't change. Theme blocks sit in `@layer theme`, so the
  unlayered `prefers-contrast: more` block wins over every theme. How to add one: `web/src/components/README.md`.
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
  are still never shown by colour alone: always with text or a symbol. The test also checks the component
  variables: references resolve on a subtree, only the owning component uses a variable, no component names a
  theme, and no theme sets a component border below 1 px (forced colours remove shadows, so the border keeps the
  edge) or a control height below 2.75 rem (44 px at the default text size).

### Icons

`Icon` owns size (`xs`/`sm` → `size-3`/`size-4`), sets `aria-hidden="true"` itself, uses `currentColor`, and
keeps a 2 px stroke at every size (stroke width set per size in `Icon.tsx`). Features pass `Icon` (or a catalog
component that uses it). Lint bans `lucide-react` imports outside `Icon.tsx`.

### Charts

Added 2026-12-24 (#302). Every chart uses uPlot: one library, not a mix. The comparison and the interaction
measurements behind the choice are in `docs/spikes/chart-library-comparison.md`. Apache ECharts was chosen
first and reversed the same day after both were tried by hand (see "Alternatives considered"). Phone numbers
below come from headless Chromium with the Pixel 7 profile, 4× CPU throttling and software rendering, median of
5 runs.

- **One thin wrapper, domain props.** Catalog chart components (for example the glucose chart) take typed domain
  data (readings, range, unit, thresholds), not uPlot options. Options, draw hooks and the gesture and slider
  code live only in the chart's catalog folder, and lint bans `uplot` imports (including its CSS) anywhere else
  (like `lucide-react`). Options are built by pure functions with unit tests. The wrapper creates both instances
  (plot and overview) on mount, calls `setData(data, false)` on change and then reapplies the window with
  `setScale`, calls `setSize` from a `ResizeObserver` and destroys both on unmount, and is safe under
  StrictMode's double mount. uPlot's own legend is off (a legend is a catalog component), and so are its
  drag-to-zoom and double-click reset, so the window changes only through our code and the URL.
- **Not in the first load.** uPlot is loaded only by the lazy route chunks that draw a chart, never by the entry
  chunk. The text summary and table do not wait for it.
- **Colours from theme tokens.** The canvas can't read CSS variables, so the wrapper resolves each token from the
  chart's own element (so `data-color-scheme` and `data-theme` apply) to an `rgba()` value. It redraws when
  `data-color-scheme` or `data-theme` changes and on `matchMedia` changes for `prefers-color-scheme`,
  `prefers-contrast` and `forced-colors`. No colour literals in chart options or draw hooks.
- **Hidden from assistive technology.** The wrapper's container (holding the canvases, the tooltip, the slider
  and the overlays) is `aria-hidden` with nothing focusable inside. The chart is backed by our text summary and
  data table, as the data graphics rules in `docs/process/review-frontend.md` require.
- **Range state and the keyboard alternative.** The visible range lives in the URL: the wrapper applies it with
  `setScale('x', …)` and writes the window back with a history replace (no new entry) when a gesture or slider
  drag ends, and on each preset or earlier/later press. Data updates keep the window. The slider and the
  gestures have no keyboard or screen reader access, so the same range controls (presets, earlier, later) are
  catalog buttons, which are also the single-pointer, non-drag alternative (WCAG 2.5.7).
- **Gestures and the overview slider are our code, on purpose.** We prefer built-ins over our own code. Here
  the built-in alternative was measured and was too slow: on the phone profile, ECharts' built-in dataZoom
  dropped 26 frames in a one-second pan (about 34 fps), 42 in a pinch (about 18 fps) and 19 in a slider drag;
  uPlot with our code dropped 0, 7 and 7. uPlot's only built-in zoom is a mouse drag-select, which conflicts
  with drag to pan and is turned off; it has no wheel zoom, pan, pinch or range slider. So:
  - wheel zoom around the cursor, drag pan and two-finger pinch (about 120 lines) follow uPlot's `zoom-wheel`
    and `zoom-touch` demos, with pointer events and pointer capture so mouse, touch and pen share one path;
  - the overview slider (about 210 lines plus about 80 lines of CSS) follows uPlot's `zoom-ranger` and
    `zoom-ranger-grips` demos: a second, small uPlot over the whole period whose select box is the window, with
    grips on its edges. Grip hit areas and the slider height are at least 24 × 24 CSS px (44 px under
    `pointer: coarse`), and a tap outside the window moves it there;
  - the page keeps scrolling: the plot sets `touch-action: pan-y`, so a vertical swipe scrolls the page while
    horizontal pan and pinch come to our code, and only the slider sets `touch-action: none`. A plain mouse
    wheel scrolls the page; the wheel zooms only with Ctrl or ⌘ held or as a trackpad pinch (which arrives as a
    wheel event with `ctrlKey`), and only then is `preventDefault` called. #192 repeats the phone pan and pinch
    measurements with `pan-y`;
  - both stay small and work on a time window, not on uPlot internals. Their window maths (clamping, zoom
    around a point, pinch, grip resize, minimum and maximum window) is a pure function with unit tests.
- **Shape plus colour.** Marks differ by symbol as well as colour (▼ below, ● in range, ▲ above), drawn in a
  draw hook at least 10 CSS px, with strokes of at least 1.5 px. Treatment markers sit outside the glucose scale.
- **No reading hidden by thinning.** The line uses uPlot's default linear path, which keeps the lowest and
  highest reading in each pixel column, so no low or high is lost; spline or other path builders are not used.
  Any down-sampling added later must keep every local low and high (min/max per bucket), never an average or
  LTTB, so the plot always agrees with the table.
- **Gaps stay gaps.** Where readings are missing for more than twice the expected interval, the wrapper inserts
  `null` so the line breaks (`spanGaps: false`); a line never bridges missing data.
- **Our text, our units.** Axis labels and tooltip text come from our formatters only: i18next strings, `Intl`
  date formats in the active locale, and the glucose formatter for mg/dL and mmol/L. uPlot's default date and
  value formats are never shown. The axis font is resolved from the chart element's computed style, so it
  follows the user's font size, and is redrawn with the colours.
- **Tooltip.** It doesn't cover the reading under the pointer, stays while the pointer is over the plot, and
  hides on `pointerleave` and on Escape (WCAG 1.4.13).
- **Style.** The clean style plus a cheap subset: the time-in-range strip and range colours in the overview
  slider, the line coloured by range, night shading, a "now" line, a dot on the latest reading that pulses at
  most three times (under 5 s) when a new reading arrives and then stays still (a CSS overlay, not canvas
  drawing), and animated preset jumps (a short easing cancelled by any input). Range colour on the line, strip
  and overview is colour only; the band, dashed thresholds, shaped marks and the text summary carry range and
  time in range. The range-coloured line keeps 3:1 against the surface, the target band and the night shading
  in every theme, checked by the theme test. Glow, blurred tooltips, gradient area fills and spline lines are
  not used: they cost the most phone frame time and lower contrast.
- **Reduced motion.** Under `prefers-reduced-motion` the dot does not pulse and presets jump without easing,
  and the wrapper follows changes to the setting.
- **No inline styles, no HTML strings.** The tooltip and overlays are elements built with `textContent` and
  token classes; `innerHTML`, string templates and `style` attributes are not used (the spike's tooltip used
  `innerHTML`, so its code is not copied as is). Positions and sizes are set through the CSSOM
  (`element.style.transform`, as uPlot itself does), which the CSP allows. The tooltip stays inside the chart's
  container.
- **Forced colours: known limitation.** The browser does not force canvas pixels. Under `forced-colors: active`
  the wrapper resolves system colours (`CanvasText`, `Canvas`, `GrayText`) instead of the tokens, the dot does
  not pulse, and range is still told by shape. The slider window and grips have a border, not only a
  background, so they stay visible. The text summary and data table follow forced colours natively.
- **Tests.**
  - Unit tests: window maths; gap insertion gives `null`; option builders (symbol per range, minimum sizes,
    legend, drag-to-zoom and double-click reset off, no colour literals, font from computed style); reduced
    motion (no pulse, no easing); forced colours (system colours).
  - Component tests, behaviour only: the hidden container; summary and table against the fixture; range
    buttons and the URL; new data keeps the window; a slider drag updates the URL once, at the end, without a
    new history entry; a plain wheel over the plot is not prevented while Ctrl+wheel zooms; Escape hides the
    tooltip; the dot stops pulsing; both instances are destroyed on unmount, also under StrictMode. No canvas
    pixels are read.
  - End-to-end: on a touch profile, a vertical swipe that starts on the chart scrolls the page; the CSP smoke
    test opens a chart with a tooltip shown and the slider dragged.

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
  from the pictures in the pull request. The token rules are static analysis (lint and theme test), not UI tests.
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
- **Screenshots are for review and debugging only.** Vitest saves one of every failed test to
  `web/test-results/attachments/`, and CI uploads `web/test-results/` as an artifact when the `web` job fails.
  `screenshot()` saves a picture to `web/test-results/screenshots/<setup>/` only on demand (`mise run
  screenshots:web [spec…]`, amended 2027-01-02, #520): taking one in every run cost time and nobody looked at
  them. A pull request that changes the UI shows the pictures of its changed states. They are gitignored, never
  committed and never compared.
- **One fixed image:** CI runs the web job in the Playwright image `mcr.microsoft.com/playwright:v<version>-noble`
  pinned by digest, with the same version as the installed `playwright` package; `mise run test:web:docker`
  runs the same image locally, so screenshots look the same everywhere. `web/playwright-image.test.js` keeps
  the two image references and the package version in step.

### Installable app (PWA)

Added 2026-12-23 (#224), build plumbing moved to `vite-plugin-pwa` 2026-12-28 (#394). `vite-plugin-pwa` in
`injectManifest` mode writes the web app manifest and bundles the hand-written worker (`web/pwa/sw.js`, which
imports `web/pwa/routes.js` and `web/pwa/sw-logic.js`) into classic `dist/sw.js`. Caching stays in
`sw-logic.js`. Workbox runtime modules are deliberately not imported (no `workbox-precaching` /
`workbox-routing` / `workbox-strategies`). A local Vite plugin (`web/pwa/plugin.ts`) still adds the icon and
`theme-color` tags. Icons are generated from SVG sources and committed (details in `docs/process/ui.md`).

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

- **Apache ECharts for charts (#302):** chosen first on 2026-12-24, reversed the same day. Zoom, pan, pinch, the
  range slider, tooltips and animations are built in, set by configuration. But it adds about 193 kB gzip
  against uPlot's 27.5 kB, and on the throttled phone profile it ran at about 34 fps in pan and 18 in pinch (26
  and 42 dropped frames in one second, against uPlot's 0 and 7); trying both by hand on a phone matched the
  numbers. Rejected for uPlot plus small gesture and slider code of our own.
- **Other chart libraries (#302):** Recharts, visx, Chart.js, Nivo and Observable Plot were compared. Recharts
  has no zoom or pan in a released version and was slowest in gestures. visx leaves the look and axes to us.
  Chart.js depends on a slow-moving annotation plugin. Nivo is larger (about 94 kB gzip) and slower than uPlot,
  with one maintainer and no recent release. Observable Plot fails the CSP. Details in
  `docs/spikes/chart-library-comparison.md`.
- **`vite-plugin-pwa` / Workbox for the manifest and service worker:** adopted 2026-12-28 (#394) for
  injectManifest build plumbing only. 2.0.0 lists Vite 8 in its peer range. Caching stays hand-written:
  Workbox strategies cannot keep this app's cache names, the 502/503/504 navigation split, or the no-`cache.put`
  rule. Cost at adoption: `web/pnpm-lock.yaml` `packages:` grows from 340 to 631 entries (+291), dev-only, 3
  moderate audit advisories (`glob` / `minimatch`, build-time). `audit:web` (`--audit-level high`) still
  passes. Nothing from that tree reaches the binary.

- **Biome instead of ESLint + Prettier:** one fast tool, but no type-aware rules comparable to
  `strictTypeChecked` and no equivalent of the i18next literal-string rule. Rejected: the lint rules are the point.
- **Storybook for the catalog:** the standard tool, with docs and visual testing add-ons, but it is a second
  build system with a large dependency tree to keep current, its own config for Tailwind and i18n, and stories
  in its own format. Rejected: a dev-only route rendering `*.catalog.tsx` files gives us the catalog with the
  app's real providers and no extra toolchain. Revisit if the catalog needs docs or interaction tooling we'd
  otherwise build.
- **Screenshot comparison (`toMatchScreenshot` baselines):** catches visual regressions automatically, but
  pixel comparisons are flaky across font rendering and browser updates and turn every token change into a
  baseline update. Rejected for now; visual regressions are reviewed from the pictures in the pull request instead.
- **Default Tailwind scales with a "use tokens" convention:** less setup, but nothing stops `bg-blue-500` or
  `rounded-lg` from creeping in, and then a restyle means editing components. Rejected: cleared scales plus lint.
- **Component-named tokens (`rounded-card`, `shadow-dialog`):** read nicely, but every new component adds a
  token and the theme turns into a list of components. First rejected; accepted in #514 as a short second layer on
  top of the shared scales, because with shared scales alone a theme can't restyle buttons without also changing
  inputs and alerts.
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
