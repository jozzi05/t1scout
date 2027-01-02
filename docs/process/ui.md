# UI development

The stack, the theme and the testing rules are decided in [ADR 0004](../adr/0004-frontend-stack.md).
This page is the day-to-day process.

## Who the UI is for

People with diabetes, including people with low vision, colour-vision deficiencies or who use a screen
reader, looking at values they act on. Target: WCAG 2.2 AA from the first screen. Interactive components are
built on React Aria Components; nothing is signalled by colour alone; every page has a `main` landmark, one
`h1` and the right `<html lang>`.

Charts and other data graphics follow the data graphics rules in
[review-frontend.md](review-frontend.md) (accessibility fallback and matching table, shape-plus-colour
marks and minimum sizes, SVG geometry, separate treatment scale, dense series, and forced-colours checks on
a light colour scheme).

## Component catalog first

The UI is built from a small catalog of reusable components in `web/src/components/`, indexed in
[web/src/components/README.md](../../web/src/components/README.md). The catalog page, `/dev/components`,
shows every component in every state. It exists only in development builds (`pnpm dev`): the route is behind
`import.meta.env.DEV` and lazily imported, so release builds don't contain it. There is no switch to enable it
in a release.

Rules:

1. **Before writing UI, read `web/src/components/README.md`** and reuse what is there.
2. If a building block is missing, it gets **its own issue and PR**: component, catalog entry, page object,
   tests, with no feature code. Layout:
   `web/src/components/<Name>/{<Name>.tsx,<Name>.po.ts,<Name>.test.tsx,<Name>.catalog.tsx}`; add a row to the
   README index.
   Each `<Name>.catalog.tsx` default-exports a `CatalogEntry` (`{ name, states: [{ id, render, fullPage?: true }] }`, typed in
   `web/src/catalog/entry.ts`), where `name` matches the `<Name>` folder and each state `id` is kebab-case.
   `web/src/catalog/entries.ts` discovers them automatically via `import.meta.glob`. Identifiers on the dev-only
   catalog page (component names, state ids) are not translated; any prose on it (title, empty state, preview
   link, not-found page) is.
   Components that render page landmarks (`main`, banner, main navigation) use `fullPage: true`. The catalog
   listing shows the translated preview link instead of calling `render()`, and the state renders alone at
   `/dev/components/<entry>/<state>` (kebab-case segments, no dots, no empty segments). The preview URL
   resolves only full-page states; any other URL renders the not-found page. Both the preview route and the
   pathname matcher sit behind the same `import.meta.env.DEV` + lazy gate as `/dev/components`.
   `web/src/catalog/` is dev tooling, the one place with styled elements outside catalog components (tokens only,
   minimal layout).
   Design prototypes (whole screens with made-up data, [docs/design/README.md](../design/README.md)) live in
   `web/src/catalog/prototypes/<Name>/` with the same entry format, all states full-page. The catalog's
   "Design direction" switch (`?theme=calm|signal|warm`, carried by preview links) sets `data-theme` on
   `<html>`, so every component and prototype can be seen in each candidate direction. The candidate themes
   live in `web/src/catalog/directions.css` until one is picked; `docs/design/screenshots/` is the one set of
   committed pictures (a design record, not test output).
3. Feature work only assembles catalog components. No styled elements inside features or pages.
   Pages live in `web/src/pages/` (`<Name>Page.tsx`, plus `<Name>Page.po.ts` and `<Name>Page.test.tsx` once a
   page has its own content or interactions), compose only catalog components, and are registered in
   `web/src/app/router.tsx` as lazy routes (the 404 page and route fallbacks are bundled eagerly) with shared
   `linkOptions` targets in `web/src/app/links.ts`.
4. Styling uses only the theme's tokens (`web/src/styles.css`); lint rejects anything else. A restyle or a new
   theme edits only that file.
   - Class maps in `.ts` and `.tsx` files must be named `*Classes` or `*ClassNames` (e.g. `toneClasses`) so
     token lint checks their values. Maps with other names are not checked.
   - State variants: use React Aria's bare data attributes (`data-pressed:`, `data-focus-visible:`,
     `data-disabled:`, `data-invalid:`), never bracket variants (`data-[pressed]:`). Use `aria-*:` variants
     only for native ARIA attributes on plain HTML elements (e.g. `aria-invalid:border-danger` on an `<input>`).

## Build and serving

Release builds embed `web/dist` in the server binary (`mise run build`); the server answers every path no API
route matches with the UI (crates/t1scout/src/ui.rs). In development the UI comes from the Vite dev server
(`mise run dev:web`), which forwards exactly `/api`, `/healthz`, `/pebble` and `/socket.io` (and paths below
them, not `/apiary`) to `mise run dev:server`. Vitest never gets this proxy: specs use the mocked API client.

- **Client routes never contain dots** in any path segment (`/settings/profile`, not `/report.v2`): a path whose
  last segment has a dot is treated as a file and is a 404 when no such file exists, never `index.html`.
- **Hidden (`.`-prefixed) path segments are never served**, even when the file is embedded.
- **Client routes never contain empty segments** (`/settings//x`); only a trailing `/` is allowed.
- **Client routes never start with a server prefix**, in any letter case: `/api`, `/pebble`, `/socket.io`,
  `/healthz` (and each Nightscout root route added later) are never answered with the UI, nor is `/assets/`.
- **`web/public/assets/` is reserved.** The server caches everything under `assets/` as immutable for a year, so
  only Vite's content-hashed output may go there; `mise run build:web` fails if that folder exists. Unhashed
  public files (e.g. `favicon.svg`) live directly in `web/public/` and are revalidated on every load.
- **Strict Content Security Policy.** The UI is served with `script-src 'self'; style-src 'self'; img-src 'self'`
  and no `data:` URLs (the full policy and its rationale live in one place, `crates/t1scout/src/ui.rs`): no inline
  scripts, no `<style>` injection or `style` attributes in markup, no `eval`. The build inlines no assets
  (`assetsInlineLimit: 0`) and ships no source maps. `mise run test:ui:embedded` builds the release binary, loads
  its UI in headless Chromium and fails on any violation, uncaught error, failed request or same-origin
  response with status 400 or above.

### Installable app (PWA)

- **Manifest:** production builds only. `vite-plugin-pwa` writes `dist/manifest.webmanifest` from
  `webManifest()` and adds the manifest `<link>` to `index.html`. The local plugin `web/pwa/plugin.ts` adds
  the icon and `theme-color` tags. The dev server, Vitest and the catalog don't change. The shipped manifest
  has no `description`. `lang` is `"en"` because it describes `name` / `short_name`, which are the same in
  every language. Its colours are the light `--color-surface`, converted from the theme by
  `web/pwa/oklch.js`, and a node test keeps them equal.
- **`theme-color` follows the system colour scheme** (`prefers-color-scheme`), not the in-app light/dark
  override: the tags are static and nothing rewrites them at runtime.
- **Icons:** `web/pwa/icon.svg` (any) and `web/pwa/icon-maskable.svg` (full bleed, glyph inside the central 80 %)
  are placeholder artwork. Their `{{primary}}`/`{{on-primary}}` placeholders become the light token values.
  `mise run icons:web` renders them with Playwright's Chromium into `web/public/icons/` and records an input hash
  in `web/pwa/icons.inputs.sha256`. Commit the PNGs. Builds and Docker need no browser. If the sources or those
  tokens change without regenerating the icons, `mise run test:web` fails with "icons are stale".
- **Root only.** The manifest's `id`, `start_url` and `scope` are `/`. Hosting under a subpath is not supported.
- **Installing needs a secure context** (HTTPS, or `localhost`). A plain-HTTP LAN address still serves the UI,
  but browsers won't offer to install it. There's no workaround by design.
- **Checked in CI:** `web/e2e/pwa.test.js` (`mise run test:ui:embedded`) asks Chromium for installability
  errors on the release build and expects none, verifies Cache Storage matches every file in the build output
  except `sw.js` with API and `/socket.io` requests bypassing the worker (cache privacy), and verifies `/` and
  `/reports` load offline from the worker with CSP and the offline banner (offline shell).
- **Service worker and privacy:** `vite-plugin-pwa` injectManifest bundles `web/pwa/sw.js` (which imports
  `routes.js` and `sw-logic.js`) into a classic `dist/sw.js` and injects the Workbox precache list. The worker
  precaches the app shell only, keyed by a hash of that list (`t1scout-shell-<VERSION>`). There is
  **no runtime caching**: `cache.put` is banned,
  and API responses (including auth), `/socket.io`, `/pebble` and `/healthz` must never be stored in Cache
  Storage. Non-shell requests bypass the worker completely. Client-route navigations fall back to cached
  `/index.html` on network failure or reverse-proxy `502`/`503`/`504` responses; other HTTP errors pass
  through.
- **Offline behaviour:** `AppLayout` renders a warning `Alert` in `AppShell`'s `status` slot stating that
  data is not live, for either of two causes, with different words:
  1. **This device is offline** (`offline-alert`): `navigator.onLine` is `false` (or on the `offline` event).
     This wins; while the device is offline the server is not checked at all.
  2. **The server can't be reached** (`server-unreachable-alert`): `useServerStatus()` checks `GET /healthz`
     through TanStack Query (every 30 s, every 10 s while failing, not in a hidden tab, again on focus and
     reconnect; a check without an answer fails after 10 s). The notice shows only after the query's retry
     also failed, so one short failure never shows it, and goes away on the next successful check without a
     reload. Only no answer (network error or timeout) and 5xx count; 401/403 and other 4xx mean the server
     is there and are never shown as "can't be reached".
     The notice says when the server last answered (a fixed time, so the status region announces it once)
     and that the app keeps trying by itself.
  Both are announced politely by the always-present status region; neither `Alert` sets `announce`. Known
  limit: a failing data query does not raise the notice by itself; it appears with the next failed check,
  normally within a minute. The notice tells people they don't need to reload, so data pages must refetch by
  themselves once the server is reachable again.
  On data pages, offline or unreachable with no data shows `Skeleton` or `ErrorState`, **never**
  `EmptyState` ("No readings"): absent data is not "no data".

## Testing

- **Component tests:** Vitest browser mode, one spec per component, with one test per catalog state rendering
  the component directly (`renderWithProviders(<EmptyState … />)`). No imports of `*.catalog.tsx` or access to
  `.states`, no `if`/`switch`/ternary branching (ternaries inside JSX attributes or spreads are allowed), no
  loops inside tests, and no loops generating tests. `test.each` is allowed only with an inline literal table
  of inputs, never catalog states. `CatalogPage.test.tsx` ("renders default discovered entries accessibly") is
  the single catalog-wide axe smoke test. Test-only controls (focus targets, triggers) use the catalog `Button`,
  never a raw `<button>`.
- **Page tests:** pages render against a **mocked typed API client** (`createMockApiClient` passed to
  `renderWithProviders(ui, { apiClient })`) that returns fixture data in the exact API format, so every
  page can be rendered quickly without a server. Page specs follow the same rules as component specs.
- **End-to-end (few):** Playwright against the real binary with a seeded temporary SQLite database,
  only for flows mocks can't prove (import, login, uploader → chart update).

How specs are written (details in ADR 0004):

- Test behaviour, never styling: no assertions on classes, computed styles, colours or sizes.
- Use page and component objects (`<Name>.po.ts` extending `web/src/test/component-object.ts`), which call
  `getByTestId('kebab-case-id')`. A simple spec (no interactions, test ids looked up only in that spec) may
  call `getByTestId` directly; once it interacts, the component or page has a `.po.ts`, or the lookup is
  repeated in another spec, it goes through the object. Objects assert `toHaveRole`, `toHaveAccessibleName`
  and `aria-*` state in `expectAccessible()` (a simple spec asserts them inline), and specs call
  `expectNoAxeViolations()`. Specs get objects with `X.find(locator)` and assert through their `expect*`
  methods (details in [review-frontend.md](review-frontend.md)).
- Render in English with `renderWithProviders()`, and take expected text from `en('some.key')`; never type
  user-visible text into a spec.
- Screenshots are taken only on demand, to show a UI change in its pull request; `mise run test:web` and CI
  take none. Call `screenshot()` only for a state a pull request has to show, once per state (a test named
  `<state-id>: …` has one; another test only if no other test in the spec pictures the state it ends in).
  The pictures are not committed or compared. Vitest always saves a picture of a failed test in
  `web/test-results/attachments/`, and a failed CI run uploads `web/test-results/`.
- To make the pictures for a pull request, run the specs of the changed states with screenshots on:
  ```bash
  mise run screenshots:web src/components/Button/Button.test.tsx   # paths in web/; several or folders; none = all
  ```
  It runs only those specs in the pinned Playwright image CI uses (needs Docker), after clearing
  `web/test-results/screenshots/`, and saves `desktop-light/` and `phone-dark/` pictures under
  `web/test-results/screenshots/<setup>/<spec path>/`. Copy the ones of the changed states to
  `<body-file>.shots/` with short names and show them in the pull request's Screenshots section; a change with
  nothing visible writes `No visual change: <why>` there instead.
- A picture is saved only when the window is as wide as its setup, so `phone-dark/` holds only 320 px wide
  pictures: a test that sets a desktop window (`page.viewport(1280, 800)`) is pictured only under
  `desktop-light/`, and one that sets 320 px only under `phone-dark/`.
- Without Docker, `T1SCOUT_SCREENSHOTS=1 mise exec -C web -- pnpm exec vitest run <spec…>` also saves them, with
  the host's fonts and browser. It does not clear earlier pictures, so delete `web/test-results/screenshots/`
  first.
- A state that shows portalled content (open Select listbox, Dialog, Toast) calls `expectNoAxeViolations()` on the
  whole document (or on the portal root); `container` misses the portal.
- A viewport size set in one test carries over to later tests in the same file, so each test that cares about
  viewport sets its own.

## i18n and units

- Every user-visible string uses a translation key with `en` and `pl` values. CI fails on missing keys and
  missing Polish plural forms.
- Generic words that mean the same in every context (Save, Cancel, Close, Delete, Retry, Success:, Warning:, …)
  use one `common.*` key in `en` and `pl`. A feature key is only for text specific to that place (for example
  "Delete reading"). Do not add a second key whose English text copies a `common.*` value. Catalog sample keys
  stay for demo sentences; generic button labels on the catalog use `common.action.*`. Tone prefixes for
  `Alert`, `Toast` and `Pill` live in `common.tone.*` (`Pill` keeps its own "Problem:" key, `pill.tone.danger`).
  Unit labels use `common.unit.mgdl`, `common.unit.mmol`, `common.unit.insulin` and `common.unit.carbs`.
  The duplicate test in `web/src/i18n/commonDuplicates.test.ts` enforces this rule. Exceptions live in the
  allowlist in `web/src/i18n/commonDuplicates.ts`; every entry needs a reason.
- Glucose values are stored in mg/dL and displayed in the user's unit (mg/dL or mmol/L) via one shared
  formatter. The shared formatter (`web/src/glucose/format.ts`) converts with `MMOL_TO_MGDL = 18.01559`
  (ADR 0006 §5); no other module in `web/` converts units or writes the factor. A later mmol/L → mg/dL
  conversion (settings, careportal) is added to `format.ts` with Nightscout's rounding.
