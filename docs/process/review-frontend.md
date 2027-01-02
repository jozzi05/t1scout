# Review standard: frontend

Every change under `web/` is reviewed against this document twice: **the plan before work starts** (design review)
and **the code before merge** (code review). Changes to the standard update this file in the same pull request.
The stack is decided in [ADR 0004](../adr/0004-frontend-stack.md); the process for UI work is in [ui.md](ui.md).

The UI shows data people act on (glucose, insulin, carbs). A wrong unit, a stale value shown as fresh or an alarm
colour that can't be read is a safety problem, not a cosmetic one.

## Rules

**Design system first.** Screens are assembled from the component catalog (`web/src/components/`, indexed in its
`README.md`). Check the catalog before writing UI. A missing component is built as a catalog component, with its
states, tests and the pictures of its states, in its own pull request before the feature that needs it. Components compose
catalog components (`Card`, `Button`, …) rather than redefining their look, so a change in one place applies
everywhere. Styling elements inside a page, or adding a near-duplicate of an existing component, is not
accepted.

**Restyle by editing the theme only.** Tailwind's default palette and scales are cleared; components use only the
tokens our theme defines:
- colours by role: `primary`, `secondary`, `accent` (each with `on-*`), `surface`, `surface-raised`, `on-surface`,
  `muted`, `border`, `focus-ring`, `danger`/`warning`/`success`, and `glucose-urgent-low`, `glucose-low`,
  `glucose-in-range`, `glucose-high`, `glucose-urgent-high`, and `stale`;
- radius, shadow and text size as a small neutral scale (`rounded-sm|md|lg|full`, `shadow-sm|md|lg`,
  `text-sm|base|lg|xl…`) whose values live in the theme;
- component variables (`rounded-button`, `shadow-card`, `min-h-input`): a short second layer that defaults to the
  shared tokens, so a theme can restyle one kind of component. Only the owning component uses them, and a new one
  needs a reason why a theme would change it (`README.md` "Component variables"). A component colour comes with its
  contrast pairs in `theme.test.js`. A variable that refers to another one is declared in the
  `:where(:root, [data-theme])` rule, never in plain `@theme`.

Never palette colours (`bg-blue-500`), arbitrary values (`p-[7px]`, `rounded-[7px]`, `bg-[#fff]`) or inline
`style`. Lint rejects classes the theme doesn't define in `src/**/*.{ts,tsx}`. Name class-map variables
`*Classes` or `*ClassNames` (e.g. `toneClasses`) so lint checks their values. For state variants, use React
Aria's bare data attributes (`data-pressed:`, `data-focus-visible:`, `data-disabled:`, `data-invalid:`), never
bracket variants (`data-[pressed]:`, `aria-[invalid=true]:`); use `aria-*:` only for native elements.

**Accessible from day one.** t1scout is built for people with disabilities, including low vision, colour blindness
and screen-reader users. Accessibility is a requirement of every change, not a later pass:
- Interactive components are built on unstyled, accessible primitives (React Aria Components), which provide
  keyboard, focus and screen-reader behaviour; we add only token styling. Hand-rolled interactive widgets are not
  accepted when a primitive exists.
- Every screen works with a screen reader and with the keyboard alone: semantic HTML first, correct roles and
  accessible names, headings in order, landmarks, visible focus, live regions for values that update (new readings,
  alarms), no keyboard traps.
- Required and invalid states must reach assistive technology for non-input triggers (button-based fields:
  required as a word in the accessible name, invalid as the error text in the accessible description; never
  aria-required/aria-invalid on role button).
- Nothing is conveyed by colour alone. Glucose ranges, alarms and states always carry text or an icon with an
  accessible name as well.
- The theme supports alternative themes without code changes: all colour comes from role tokens, so themes for
  colour blindness (deuteranopia, protanopia, tritanopia) and high contrast are a token set. Styles respect
  `prefers-contrast`, `forced-colors`, `prefers-reduced-motion` and the user's font size (sizes in `rem`, layout
  usable at 200% zoom and 320 px width). A transparent border or a background-only indicator changes in forced
  colours; check selected/active cues with DevTools forced-colors emulation.
- Contrast meets WCAG 2.2 AA in every theme (4.5:1 text, 3:1 large text and UI parts, focus indicators included).
- A focus ring drawn on a coloured fill has at least 3:1 against that fill (WCAG 2.2 AA, both colour
  schemes). Prefer an inset ring on the control’s own fill, as with `quiet-on-tone`, when the outer
  `focus-ring` would sit on a `warning`, `danger` or `success` fill. The ring is inset far enough that
  the fill shows on both sides (e.g. `-outline-offset-4`) so it contrasts with the fill and does not
  merge with what is behind the control. `theme.test.js` checks every ring/fill pair the UI draws. An
  element with `outline-none` that shows a ring on `data-focus-visible:` also sets
  `data-focus-visible:outline-solid`.
- Tests prove it: role, accessible name and ARIA state asserted on every element a test uses, keyboard
  interaction tests, and an automated accessibility check (axe) on every component state and page. Lint includes the
  JSX accessibility rules.

**UI tests check behaviour, not styling.** Assert what the user gets: rendered content, roles and accessible names,
keyboard and focus, interactions, states. Never assert class names, computed styles, colours,
sizes or pixels. Screenshots are a review aid; CI never compares them. Lint bans `toHaveClass`, `toHaveStyle`,
`toMatchScreenshot`, `toMatchSnapshot`, `toMatchInlineSnapshot`, `getComputedStyle`,
`toHaveAttribute`/`getAttribute`/`hasAttribute`/`getAttributeNode` with `'class'`/`'style'`
(string or static template literals), and `.className`/`.classList`/`.style` (dot or computed
string access) across `src/**/*.test.{ts,tsx}`, `src/**/*.po.ts` and `src/test/**`.
A no-horizontal-scroll check
(`expectNoHorizontalScroll()`, called from `expectNoAxeViolations()`) is an allowed behaviour assertion
(reflow, WCAG 1.4.10). Every spec runs in `desktop-light` (1280×800) and `phone-dark` (320×640); a test that
changes viewport must set the size it needs rather than relying on a previous test.

UI tests render in English only and never hard-code user-visible text: expected text comes from the English
translations by key (the test helper next to `renderWithProviders`), so updating a translation never breaks a test.
The exception is **locale-plumbing tests** (e.g. verifying that `AppProviders` passes the active locale to React
Aria so decimal separators format and switch at runtime), which build expected output with `Intl` and read labels
from the active i18n instance.
The translation files themselves are checked by unit tests (every `en` key exists in `pl` with the right plural
forms, no empty values).

Tests find elements by a stable `data-testid` (kebab-case, describing the thing, e.g. `reading-value`, set in the
component itself), never by CSS selectors, classes, tags or text. On the element found, they assert what assistive
technology gets: its role, accessible name (from the English translations by key), and ARIA state where relevant.

**Specs use page objects, composed like the UI.** A spec finds elements through page and component objects.
The exception is a **simple spec**: no interactions, and its test ids are looked up only in that spec. It may call
`getByTestId` directly (still test ids only, with role, name and state asserted and `expectNoAxeViolations()`).
Once a spec interacts, the component or page already has a `.po.ts`, or the same lookup appears in a second
spec, it goes through the object:
- Every catalog component ships a **component object** next to it (`web/src/components/<Name>/<Name>.po.ts`)
  extending `ComponentObject` (`web/src/test/component-object.ts`). It knows the component's test ids, exposes
  what a user can do with it (`press()`, `fill(value)`, `select(option)`) and asserts what they can perceive
  via `expect*` methods (`expectAccessible()` for role, name and ARIA state, `expectValue(expected)`,
  `expectDisabled()`). Getters stay allowed only as private helpers or for interaction flow. It is scoped to a
  root element, so the same object works wherever the component appears.
- Every object has `static find(container: Container = page)` that looks up its root via
  `container.getByTestId(...)`; pass the container (e.g. the render result's `locator` or a parent locator)
  when more than one instance may be rendered. Components used several times per screen accept options,
  `static find(container: Container = page, { testId = '...', ... })`, so callers can target a specific instance.
- Content rendered in a portal (popover, listbox, menu) is looked up at `page` level by a test id derived from
  the component's root id, never by a fixed id.
- A state that shows portalled content (open Select listbox, Dialog, Toast) calls `expectNoAxeViolations()` on the
  whole document (or on the portal root); `container` misses the portal.
- To prove a disabled or pending control fires no action on click, Playwright's actionability check would time
  out on a normal click; expose a dedicated forced-press helper (e.g. `pressIgnoringState()` calling
  `click({ force: true })`) on the component object instead of calling `{ force: true }` inline in specs.
- Specs read as steps and pass variable text into the object's `expect*` methods (taken from `en('key')`).
  In object-based specs, inline `expect`/`expect.element` on an object's locators or return values is a finding.
  (The simple-spec exception above still allows inline expects on direct `getByTestId` lookups.)
- A **page object** (`<Page>.po.ts` next to the page) is built from component objects and smaller page objects
  created with `Child.find(this.root)` (scoped to its own root, not `page`), adding only what is specific to
  that page (`dashboardPage.header.menuButton.press()`).
- A new component or page comes with its object in the same pull request; an existing object is extended rather
  than duplicated. Locators duplicated across specs, inline lookups of a component or page that has an object,
  or a second object for the same component are findings.

## Design review (before code)

The plan names the components (existing catalog components it reuses and any new ones), routes, data flow, state,
dependencies and tests. Check:

1. **Architecture:** fits ADR 0004 and design-system-first; data through the typed API client and TanStack Query, no
   fetching in effects; state local, derived values computed; typed routes and search params; no new global state
   library or abstraction without an ADR. Each piece names the platform API, React or React Aria feature, existing
   dependency or package that does it; custom code needs a written reason (what was checked, why it doesn't fit).
2. **Styling:** the token rule above; dark mode is a token swap; mobile first.
3. **Security:** no `dangerouslySetInnerHTML` or unsanitised HTML/Markdown from data (notes and treatments carry user
   text); tokens and secrets never in `localStorage`, URLs, logs or error reports ([auth.md](../api/auth.md)); no
   secrets in the bundle or `import.meta.env`; works under a strict Content Security Policy (no inline scripts,
   no `eval`); external links use `rel="noopener noreferrer"`; few, maintained dependencies. CSP compliance is
   proven by an automated smoke test against the built app (`mise run test:ui:embedded`); the CSP lives in one
   place (`crates/t1scout/src/ui.rs`); loosening it is a reviewed decision.
4. **Accessibility and medical display** (see "Accessible from day one"): React Aria for interactive behaviour;
   keyboard use and visible focus;
   labels and accessible names; WCAG AA contrast in both themes; focus indicator contrasts with the fill
   it is drawn on; low and high never signalled by colour alone;
   units always shown and converted by the shared formatter; numeric entry never silently changes a typed value
   (no clamping, rounding or grouping on commit); error messages say how to fix the input (WCAG 3.3.3: expected
   format, range or step with unit), and server-side validation messages reach the field; stale data visibly marked;
   locale-aware dates and numbers; landmark components (`main`, banner, main navigation) are reviewed as
   full-page catalog states (`fullPage: true`), listed with a preview link and rendered alone at
   `/dev/components/<entry>/<state>`.
5. **i18n:** every user-visible string (including `aria-label`, `title`, `alt`, placeholders, errors) exists in `en`
   and real Polish `pl`, with proper plural forms. Generic words reuse `common.*`; a feature key only when the
   text is specific to that place.
6. **Tests:** behaviour only (see above): component states, page states (loading, empty, error) against the mocked
   API client through page objects (a simple spec may call `getByTestId` directly; elements found by test id,
   accessibility asserted); pictures of the changed states in the PR (desktop light and phone dark, from
   `mise run screenshots:web`); end-to-end only for API + UI paths.
7. **Data graphics:** every chart is `aria-hidden`, backed by a text summary and a data table that agree with the
   plot (including meter vs sensor values). Marks are told apart by shape and colour, never colour alone, with a
   minimum drawn size of 10 CSS px and non-scaling strokes of at least 1.5 px (WCAG 1.4.11). Size and position
   come from SVG geometry attributes, never CSS sizes on nested `<svg>` elements. Non-glucose markers
   (treatments) sit outside the glucose scale. When point spacing is smaller than the mark size, use a line or
   thinned marks. Under `forced-colors: active`, every hidden legend or key graphic maps to system colours (colour
   set on an HTML wrapper or via an explicit rule; an `<svg>` with its own colour class is not forced).
   Canvas charts (uPlot, ADR 0004) take their colours, font and motion from the shared theme resolver
   (`components/Chart/theme.ts`) and redraw when the scheme or contrast changes; sizes come from one constant
   (`CHART_SIZES`). Tooltips are DOM nodes with token classes and `textContent`, never HTML strings or a `style`
   attribute (`style-src 'self'` blocks them). Chart code may set an element's computed position or size through
   the CSSOM (`transform`, `width`, `left`) and nothing else: never colour, typography or spacing. Dense lines keep
   every short low: uPlot's linear path draws the minimum and maximum of each pixel column; never thin the data
   with LTTB or similar. `uplot` is imported only inside `components/GlucoseChart/` (lint), from the lazily loaded
   module. Interaction uPlot lacks (wheel, drag and pinch gestures, the overview slider, eased window changes) is
   our own code adapted from uPlot's demos: kept small, with pure window maths and browser tests of its own.
   A drag reports at most one window per frame; the plot's props stay referentially stable (no `[]` or object
   defaults in the signature); the summary follows through `useDeferredValue` into a `memo` component; long
   lists (the tables) keep the window from before a gesture until it ends and sit in a layout-contained box. A
   frame then costs one canvas redraw and a small re-render of the controls.

## Code review (before merge)

Run first; any failure blocks:

```bash
mise run lint:web    # ESLint (strict types, hooks, literal strings, token rules) + tsc
mise run test:web    # Vitest browser mode; no review screenshots (pictures only of failed tests)
mise run audit:web   # pnpm audit --audit-level high
mise run test:ui:embedded  # runs `mise run build` first, then the CSP smoke test against the release binary
```

**Libraries first:** no hand-written focus, keyboard or ARIA handling that React Aria provides, no date, number or
unit formatting outside `Intl` and the i18n library, no fetch or cache wrappers the API client or router already
handles, and no handling of edge cases the product does not face. Each is a major, with the replacement named.

Then check every point above in the code and look at the pictures in the PR (made with `mise run screenshots:web
<spec…>`, see [ui.md](ui.md)). They are a review aid; CI does not compare them (pixel comparison is flaky).
Clipped or overflowing text is a finding; for layouts with long labels, check the Polish text by hand (it is
often longer).

For data graphics, also check:
- Plot, text summary and data table agree, including meter vs sensor values, and the chart itself is `aria-hidden`.
- Marks differ by shape as well as colour, are at least 10 CSS px, and use non-scaling strokes of at least 1.5 px
  (WCAG 1.4.11).
- Geometry comes from SVG attributes, not CSS sizes on nested `<svg>`, and non-glucose markers (treatments) stay
  outside the glucose scale.
- Dense series switch to a line or thinned marks when point spacing is smaller than the mark size.
- Canvas charts: colours, font and reduced motion from the shared theme resolver, sizes from one constant, no HTML
  strings or style attributes (CSSOM only for computed position and size), min/max per pixel column (no LTTB),
  uPlot only from the lazy chunk, tests for our own gesture and slider code, and a browser test under the exact CSP
  that drags and shows the tooltip.
- Open plot screenshots at 100 % zoom. Under `forced-colors: active` with a light colour scheme (emulation with a
  dark scheme does not force colours), every hidden legend or key graphic maps to system colours (colour on an HTML
  wrapper or an explicit rule; an `<svg>` with its own colour class is not forced). The PR body states the
  forced-colours check. A spec under emulated forced colours runs axe with only `color-contrast` disabled
  (`expectNoAxeViolations(container, { disableRules: ['color-contrast'] })`): the emulation switches the media
  query but not the system colours axe reads.

Also: strict TypeScript (no `any`, unexplained `!` or `@ts-ignore`); minimal
effects with correct dependencies; stable keys; subscriptions and timers cleaned up; lazy loading where the bundle
grows; lockfile changes match `package.json`; each new dependency justified with its size and maintenance status and at
its latest stable version (packages, Node, pnpm and tools in `mise.toml`; an older version only with a written reason
next to it, so updates are never blocked silently).

Lint rules the UI conventions rely on have a fixture violation in `web/src/lint-fixtures/`; a new or changed
rule adds or updates its fixture line. A new `no-restricted-syntax` block re-spreads the existing selector
arrays; flat config replaces rule options rather than merging them.

Component specs render the component directly, one test per catalog state, with no `.states` access, no
`if`/`switch`/ternary branching (except inside JSX attributes/spreads), no branching on state ids, no loops
inside tests, and no loops generating tests (`test.each` only with an inline literal table). Test-only controls
use catalog `Button`, never raw `<button>`. Lint enforces these rules under `src/components/**/*.test.tsx`.
`test.skipIf` / `test.runIf` only gate on an environment capability, with a one-line comment giving the reason;
never on state, data or locale.

Production CSS contains no arbitrary-value, arbitrary-property, variable-shorthand or bracket-variant utilities;
`web/e2e/dist-css-theme-only.test.js` (run by `mise run test:ui:embedded`) enforces it.

## Verdict

Findings are `blocker`, `major` or `minor`, each with a location and a concrete fix. A change is accepted only with
no blockers and no majors.
