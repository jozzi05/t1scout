# Component catalog

**Read this before writing any UI.** Features and pages only assemble the components listed here. If what
you need is missing, build it here first, in its own issue and PR ([docs/process/ui.md](../../../docs/process/ui.md)).

## Components

| Component       | What it is for                                                                                                                   | Built on                                                                                                  |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `Alert`         | Persistent inline banner (`info`, `warning`, `critical`); never colour alone                                                     | semantic HTML, `ToneMessage/`, `Button`, `Marks/`                                                         |
| `AppShell`      | Page layout with skip link, header, responsive navigation, theme choice, status slot and main landmark                           | `Link`, `Button`, `Icon`, `Dialog`, `RadioGroup`                                                          |
| `Badge`         | Count or short highlight next to something                                                                                       | none (plain HTML)                                                                                         |
| `Button`        | Primary, secondary, quiet, quiet-on-tone and danger actions, with pending and disabled states                                    | React Aria `Button`, `ProgressBar`                                                                        |
| `Card`          | Raised container with an optional heading, landmark and actions                                                                  | none (plain HTML)                                                                                         |
| `Checkbox`      | Boolean choice inside forms saved on submit, with visible label, description and validation                                      | React Aria `CheckboxField`, `CheckboxButton`, `Field/`, `Icon`                                            |
| `ConfirmDialog` | Synchronous confirmation alert dialog with Cancel focused by default                                                             | `Dialog`, `Button`                                                                                        |
| `Dialog`        | Modal dialog with title, optional description, body and explicit actions                                                         | React Aria `DialogTrigger`, `ModalOverlay`, `Modal`, `Dialog`, `Heading`                                  |
| `Disclosure`    | Expandable section with a heading trigger and collapsible content panel                                                          | React Aria `Disclosure`, `Heading`, `Button`, `DisclosurePanel`, `Icon`                                   |
| `EmptyState`    | Steady empty region with a title, optional explanation and optional action                                                       | `Card`                                                                                                    |
| `ErrorState`    | Failed-load region composed from `EmptyState`, with an optional retry action                                                     | `EmptyState`, `Button`                                                                                    |
| `Form`          | Form wrapper that prevents default navigation and drops submits while a save is pending                                          | React Aria `Form`                                                                                         |
| `GlucoseChart`  | Glucose over time with zoom, pan, presets, an overview slider, range shapes, a treatment lane, a text summary and tables         | uPlot (own lazy chunk), `Chart/`, `Disclosure`, `Table`, `GlucoseValue`, `TrendArrow`, `Button`, `Marks/` |
| `GlucoseValue`  | Glucose reading with unit, distinct range shape, range word and stale state                                                      | `web/src/glucose/`, semantic HTML                                                                         |
| `Heading`       | Semantic heading (`h1`–`h6`) with visual size decoupled from outline level                                                       | none (plain HTML)                                                                                         |
| `Icon`          | Decorative outline icon from Lucide (`xs`/`sm`, `aria-hidden="true"`, `currentColor`; `circle` is the generic Pill sample glyph) | `lucide-react` (wrapped only here)                                                                        |
| `Link`          | Inline text link or navigation item with current-page indicator                                                                  | React Aria `Link`                                                                                         |
| `NumberField`   | Numeric entry without steppers or wheel changes; preserves typed values on commit and normalises decimal separator               | React Aria `NumberField`, `Label`, `Group`, `Input`, `Text`, `FieldError`                                 |
| `Pill`          | Labelled status or value, with a tone that is never colour alone                                                                 | none (plain HTML)                                                                                         |
| `RadioGroup`    | Single choice among 2–4 visible mutually exclusive options with optional group and per-option descriptions                       | React Aria `RadioGroup`, `RadioField`, `RadioButton`, `Field/`, `Marks/`                                  |
| `Select`        | Single-selection dropdown for 5 or more options, with keyboard typeahead and accessible required/error state                     | React Aria `Select`, `Button`, `SelectValue`, `Popover`, `ListBox`, `ListBoxItem`, `Field/`, `Icon`       |
| `Skeleton`      | Placeholder for one loading region; the root is a status live region                                                             | none (plain HTML)                                                                                         |
| `Switch`        | Immediate on/off setting toggle controlled from server state, with visible label and optional description                        | React Aria `SwitchField`, `SwitchButton`, `Field/`, `Icon`                                                |
| `Table`         | Sortable data table that scrolls inside itself on phones                                                                         | React Aria `Table`, `Column`, `Row`, `Cell`, `Icon`                                                       |
| `Tabs`          | Horizontal tabbed views of the same subject, with automatic keyboard selection                                                   | React Aria `Tabs`, `TabList`, `Tab`, `TabPanel`                                                           |
| `Text`          | Body, muted and small text using the theme type scale                                                                            | none (plain HTML)                                                                                         |
| `TextField`     | Text, email, password and URL entry with visible label, optional description and translated native validation                    | React Aria `TextField`, `Label`, `Input`, `Text`, `FieldError`                                            |
| `TimeAgo`       | Locale-aware relative timestamp that ticks every minute unless `now` is fixed                                                    | `Intl.RelativeTimeFormat`, `<time>`                                                                       |
| `Toast`         | Transient notification in a named region; `warning` and `critical` never auto-close                                              | React Aria `ToastRegion`/`Toast`/`ToastQueue` (`UNSTABLE_` in 1.23, wrapped in one file), `ToneMessage/`  |
| `TrendArrow`    | Nightscout trend arrow with normalised direction and accessible name                                                             | `web/src/glucose/`, semantic HTML                                                                         |

Internal helper folders (not catalog entries): `Field/` holds shared label/description/error parts, `inputSurfaceClasses` and choice-row layout constants (`FieldParts.tsx`), the validity-to-message mapper (`fieldErrorMessage.ts`), the parts-only `FieldPartsObject` and text-input `FieldObject` (`Field.po.ts`) used by `TextField`, `NumberField`, `Select` and `RadioGroup`, and the abstract `ToggleObject` (`Toggle.po.ts`) used by `Checkbox` and `Switch`. `Marks/` holds `ToneMark.tsx`, built on `Icon`, shared by `Pill`, `Alert` and `Toast`, the decorative `aria-hidden` SVG mark `RadioMark.tsx` used by `RadioGroup`, and the glucose range and treatment shapes (`glucoseMarkPaths.ts`, drawn by `PathMark.tsx`) shared by `GlucoseValue`, the `GlucoseChart` legend and its canvas symbols. `Chart/` holds the parts any canvas chart shares: the theme resolver (`theme.ts`: token colours, font and reduced motion read at runtime, redrawn on scheme and contrast changes; `CHART_SIZES`), the error boundary for a chart chunk that fails to load (`ChartBoundary.tsx`) and the pure time-window maths for zoom, pan, pinch and slider drags (`timeWindow.ts`). uPlot itself is imported only inside `GlucoseChart/` (lint), from its lazily loaded `GlucosePlot.tsx`. `ToneMessage/` holds the shared inner layout (`ToneMessage.tsx`) used by `Alert` and `Toast`.

Usage notes:

- `AppShell`: render once per document. Supply translated navigation items with unique kebab-case ids, `currentNavId` when applicable, and page content with one `h1` (no nested `main`). The skip link targets `#main-content`. The sidebar becomes a dismissable Menu dialog below `lg`. Full-page previews can force a scheme on the shell root; it does not reach the menu portalled to `body`. The app sets the scheme on `html`, so the menu follows it too.
- `AppShell` `status`: only for app-wide connection state (e.g. a `warning` `Alert` while offline). It renders first inside `main`, in a `role="status"` region that is always present (empty when there is no status), so content inserted later is announced politely. Content present from the first render is not announced by screen readers (the region is the first thing in `main`, where the skip link and route focus land), so don't add `announce` to make it speak.
- `Alert` vs `Toast` vs `Dialog`: blocking decisions → `Dialog`; messages that must persist or need an action → `Alert`; transient confirmation → `Toast`. Glucose alarms are NOT toasts (they get their own alarm UI later). `Alert` and `Toast` are not built on `Card`: `Card` is a neutral raised surface without tone, `Alert` warning/critical surfaces are tone tokens, and `Toast`'s root must be the React Aria `Toast` element for role, focus and timers. Adding tone to `Card` would turn it into a banner.
- `Alert`: `critical` is the same tone as `Pill`'s `danger`. Set `announce` only for banners inserted after a user action; never on page load, never for glucose values or alarms. When `onDismiss` removes the banner, the caller moves focus to a sensible place. `action` is a filled catalog `Button` (`secondary` by default); never `quiet`.
- `Toast`: `ToastProvider` is mounted in `AppProviders.tsx` and creates an isolated queue (newest first, `maxVisibleToasts: 3` hides the oldest toast—even a critical one—until a visible toast closes). `info` and `success` auto-close after 6 s (paused on hover/focus); `warning` and `critical` never auto-close. `useToast()` throws outside a `ToastProvider`. The toast and the region show a focus ring when reached by keyboard.
- `Button`: one `primary` per view; `danger` labels name the action (e.g. "Delete reading", never colour alone); icon-only buttons need `aria-label`; `quiet-on-tone` is only for icon-only buttons on `warning`, `critical` or `success` fills (`aria-label` required), use `quiet` everywhere else; filled variants (`primary`, `secondary`, `danger`) draw the focus ring inside, on their own fill, so they can sit on tone fills; pass a specific `data-testid` when a screen has several buttons. `isPending` does not block form submission: wrap the form in `Form` to drop submits while saving (a single-field form still submits on Enter).
- `Dialog`: always provide a `title`; outside click does not dismiss by default (`isDismissable` defaults to `false`); Escape always closes, so a dialog never protects unsaved form input by itself; never use a dialog for non-blocking messages. A form inside a dialog uses `Form`.
- `Form`: every form that writes data uses `Form`. Return the save promise (e.g. `mutation.mutateAsync(...)`) or pass `isPending`; returning the promise also closes the gap before the re-render. A failed save is not shown by `Form`: the caller shows the error (mutation state or `validationErrors`). `action` is omitted so writes go through the typed API client. Fields stay enabled while pending so focus and values are kept.
- `ConfirmDialog`: synchronous `onConfirm` (the caller shows progress and errors on the page); `confirmLabel` names the action (e.g. "Delete reading"), never colour alone; initial focus goes to Cancel.
- `TextField`: always pass a visible `label` (never placeholder-as-label); pass `description` for helper text; `type` supports `text`, `email`, `password` and `url` (no `search`); pass a specific `data-testid` when a screen has several fields.
- `NumberField`: always pass a visible `label` and put units in `unit` (never inside `label`), using translated unit labels: glucose `t('common.unit.mgdl')` / `t('common.unit.mmol')`, insulin `t('common.unit.insulin')`, carbs `t('common.unit.carbs')`. Values are always in the display unit (conversion lives in the glucose formatter, not the field). Set `minValue` (e.g. `0`) when negative values are invalid so iOS shows a numeric keypad. The field enforces `commitBehavior="validate"`, `isWheelDisabled` and `useGrouping: false` so typed values are never silently clamped, rounded or grouped.
- `Checkbox` vs `Switch`: use `Checkbox` inside forms that save on submit (supports `name`, `value`, `isRequired`, `validate` and `Form validationErrors`). Use `Switch` for settings that apply immediately: control it from server state (`isSelected={setting}`); on a failed save the parent keeps the old value and shows an `Alert` or `Toast`; never disable the switch while saving (a disabled input drops keyboard focus). `Switch` has no `name`, `value` or validation props.
- `Select` vs `RadioGroup`: use `Select` for 5 or more options or long lists (single selection only; multi-select and combobox are out of scope). Use `RadioGroup` for 2–4 mutually exclusive options that should stay visible at once. Never use `Select` for numeric glucose entry (use `NumberField`). Option `id`s are kebab-case because `Select` and `RadioGroup` derive test ids from the root id (`<root>-trigger`, `<root>-listbox`, `<root>-option-<id>`). On a closed `Select` trigger, ArrowLeft/ArrowRight and typeahead change the selected value, like a native select.
- `Card`: headings keep the document outline (`headingLevel` 2–4; the page owns the `h1`). Set `landmark` only for main page sections, and only together with a heading. An interactive card composes `Button` or a future link; the card itself is not a control.
- `Badge`: a count or highlight next to something. Bare numbers need a caller-translated `label` (plural keys). Without `label`, the visible text is what is read.
- `Pill`: a labelled status or value (for example "IOB 1.2 U"). Values arrive already formatted by the caller (glucose and insulin via the shared formatter with unit; locale numbers). Tone must also be in the text: non-neutral tones add a mark and a translated tone word. `Pill` is not a live region; the screen decides `aria-live`.
- `GlucoseChart`: the caller owns the loaded range (`start`/`end`) and passes sensor readings and treatments in it; `unit` is required; the first window is the last `initialSpan` (24 h by default). When `start`/`end` move (new readings), the window keeps its span and place, and a window on the latest readings follows them. The glucose scale runs from 40 mg/dL to just above the highest reading in the loaded range (at most 400), so a new high can rescale it. The canvas is `aria-hidden`: the summary of the visible window and the tables are its text form, and the buttons give keyboard users every zoom and pan step. Readings appear as range shapes once each one has room, otherwise as a line. Meter readings are not shown yet. Live regions belong to the page.
- `GlucoseValue`: `unit` is required and never defaulted; `thresholds` are passed from settings in mg/dL (defaults to Nightscout `55/80/180/260`); the caller decides `isStale`; live regions (`aria-live`) belong to the page, not the component. `web/src/glucose/` is the only place that converts, rounds or classifies glucose.
- `TrendArrow`: normalises Nightscout aliases and maps unknown values to `NONE` ("No trend"); callers pass no direction for sensor errors. Live regions belong to the page.
- `TimeAgo`: pass `now` in tests/snapshots to disable ticking; invalid dates render the "no reading" placeholder without throwing. Live regions belong to the page.
- State order for a region: loading → error → empty → content. Never show `EmptyState` while loading or after an error: "No readings" on a failed fetch is a safety problem.
- `Skeleton`: placeholder for one loading region. Only `Skeleton` is a live region among these states; it announces loading once, not per bar. Error replacing loading is announced at page level later.
- `EmptyState`: title is a paragraph, not a heading. Use it only when the load succeeded and there is nothing to show. EmptyState/ErrorState is the region's surface; don't wrap it in a Card; in Table it stands alone in the empty body.
- `ErrorState`: replaces a region whose data failed to load. `Alert` sits next to content still shown. Never pass `Error.message`, server text or health values as title or body. While retrying keep ErrorState with `isRetrying={query.isFetching}` (focus stays on the pending button, presses ignored). When content arrives, the page moves focus to the region's heading.
- `Table`: always name the table (`aria-label` or `aria-labelledby`). Put the identifying column first: it is the row header. The caller sorts `items` and formats every cell (glucose via the shared formatter with unit, never raw numbers). Pass an `EmptyState` as `emptyState`; the empty message stays readable at phone width without horizontal scrolling. An empty Table needs a definite width from its parent (block, or a stretching flex/grid item; in a flex row give it `flex-1 min-w-0`). Never show a Table while loading (`Skeleton`) or after an error (`ErrorState`). No selection or row actions yet.
- `Disclosure`: `title` is rendered inside a real heading; pick `headingLevel` (2–6, default `3`) to fit the page outline. The heading contains a React Aria `Button` trigger that expands and collapses the section and keeps the disclosure look; the catalog `Button` is for actions. The chevron uses `Icon`.
- `Heading`: `level` (1–6) sets the document outline (the page owns the `h1`, never skip levels); `size` (`page`, `section`, `subsection`, `label`) is visual only and defaults from `level`. Colour inherits from the surface. No `ref` prop yet; focusability/`ref` will be added with the first page that moves focus to a heading. `EmptyState` and `Alert` titles are paragraphs, not headings.
- `Text`: `variant` supports `body` (inherits colour, safe on tone fills such as `Alert`), `muted` and `small` (use `muted`/`small` only on `surface` or `surface-raised`). Use `as="span"` for inline text inside an existing paragraph.
- `Tabs`: `label` is required and names the tablist; keep tab titles short; use `Tabs` only for switching views of the same thing, not navigation between pages (use `Link` for that). Inactive panels are unmounted, so state inside a panel (e.g. form input) is lost on tab switch; keep it in the parent.
- `Link` vs `Button` vs `Tabs`: use `Link` to navigate to a URL (inline text links or navigation menus); use `Button` for actions that do not navigate; use `Tabs` to switch views of the same subject. The `nav` variant sits on `surface` and marks the current page with `isCurrent` (bold text and a leading border bar, so it is never signalled by colour alone). Client-side navigation is wired by `AppLayout`'s React Aria `RouterProvider` bridge (fragment links starting with `#`, such as `#main-content`, focus the target element without changing history; all other links navigate via TanStack Router). External new-tab links (`target`/`rel`) and disabled links remain out of scope for now.

Each component lives in `src/components/<Name>/`:

- `<Name>.tsx`: the component. Interactive behaviour from React Aria Components; styling with theme tokens
  only; a `data-testid` on each part a test needs; every visible string through `t()`.
- `<Name>.po.ts`: its component object, extending `ComponentObject` (`src/test/component-object.ts`). Scopes
  `data-testid` lookups to the component root, provides `static find(container: Container = page)`, exposes
  actions (`press()`, `fill(value)`) and asserts perceivable state through `expect*` methods
  (`expectAccessible()`, `expectValue(expected)`).
- `<Name>.test.tsx`: behaviour and accessibility of every state, tested through `<Name>.po.ts`
  (`expectAccessible()`, `expectNoAxeViolations()`, `screenshot()`).
- `<Name>.catalog.tsx`: its entry on the dev-only catalog page, showing every state and variant.
  Default-export a `CatalogEntry` (`web/src/catalog/entry.ts`):
  ```ts
  import type { CatalogEntry } from '../../catalog/entry';

  export default {
    name: 'Button', // must match the folder name; not translated
    states: [
      { id: 'default', render: () => <Button /> }, // kebab-case state id; not translated
      // Optional `fullPage: true` for landmark components (`main`, banner, main navigation):
      // listed with a preview link and rendered alone at `/dev/components/<entry>/<state>`.
    ],
  } satisfies CatalogEntry;
  ```
  `src/catalog/` is dev tooling, the one place with styled elements outside catalog components (theme tokens
  only, minimal layout). It is not listed in the components table above.

## Theme tokens

Defined in [`src/styles.css`](../styles.css); Tailwind's own palette and scales are removed, so these are the
only values that exist. Lint rejects anything else, including arbitrary values (`p-[7px]`) and inline styles.

**Colours** (as `bg-*`, `text-*`, `border-*`, `outline-*`, …), each with a light and a dark value:

| Token                                                                                          | Use                                                                             |
| ---------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| `surface`                                                                                      | page background                                                                 |
| `surface-raised`                                                                               | cards, popovers, inputs on top of the page                                      |
| `on-surface`                                                                                   | body text on either surface                                                     |
| `muted`                                                                                        | secondary text on either surface                                                |
| `border`                                                                                       | borders and dividers of controls (3:1 on surfaces)                              |
| `focus-ring`                                                                                   | keyboard focus outline (the base CSS already applies it on `:focus-visible`)    |
| `scrim`                                                                                        | modal backdrop; in forced-colors mode the panel border keeps the dialog visible |
| `primary` / `on-primary`                                                                       | main action; links (`primary` as text)                                          |
| `secondary` / `on-secondary`                                                                   | secondary action                                                                |
| `accent` / `on-accent`                                                                         | highlights                                                                      |
| `danger` / `on-danger`                                                                         | errors, destructive actions; `danger` also as error text                        |
| `warning` / `on-warning`                                                                       | warnings (fill only, with `on-warning` text)                                    |
| `success` / `on-success`                                                                       | confirmations                                                                   |
| `glucose-urgent-low`, `glucose-low`, `glucose-in-range`, `glucose-high`, `glucose-urgent-high` | glucose ranges, as text or marks on surfaces; always with a label or symbol too |
| `stale`                                                                                        | values that are too old to trust                                                |

**Shape and type** (shared scales; pick a step):

| Kind                         | Utilities                                                                                         |
| ---------------------------- | ------------------------------------------------------------------------------------------------- |
| Radius                       | `rounded-sm`, `rounded-md`, `rounded-lg`, `rounded-full`                                          |
| Shadow                       | `shadow-sm`, `shadow-md`, `shadow-lg`                                                             |
| Text size (with line height) | `text-sm`, `text-base`, `text-lg`, `text-xl`, `text-2xl`, `text-3xl`                              |
| Weight                       | `font-normal`, `font-medium`, `font-semibold`                                                     |
| Font                         | `font-body`, `font-heading`, `font-mono`                                                          |
| Spacing, breakpoints         | Tailwind's scale (`p-4`, `gap-2`, `md:`)                                                          |
| Overlay width                | `min-w-trigger` (keeps a portalled overlay at least as wide as its trigger via `--trigger-width`) |

The radius steps come from one base value: `--corner-md` (`--corner-sm` and `--corner-lg` are derived from it). The
shadow steps are `--elevation-sm`, `--elevation-md` and `--elevation-lg`.

### Component variables

A second, short layer on top of the shared tokens. Each variable belongs to one component and defaults to a shared
value, so a theme that overrides it restyles that kind of component everywhere and nothing else. `--button-radius`,
for example, reaches every `Button`, also inside `Dialog`, `Alert`, `Toast` and `ErrorState`.

| Variable                                   | Default                            | Utility (used only by its component)   | Component                                                | Why a theme changes it                                   |
| ------------------------------------------ | ---------------------------------- | -------------------------------------- | -------------------------------------------------------- | -------------------------------------------------------- |
| `--button-radius`                          | `--corner-md`                      | `rounded-button`                       | `Button`                                                 | round or square buttons without touching cards or inputs |
| `--button-height`                          | 2.75rem (44 px)                    | `min-h-button`, `min-w-button`         | `Button`                                                 | larger targets for unsteady or numb fingers              |
| `--button-padding-x`                       | 1rem                               | `px-button`                            | `Button`                                                 | round or tall buttons need more room at the sides        |
| `--button-shadow`, `--button-shadow-hover` | `--elevation-sm`, `--elevation-md` | `shadow-button`, `shadow-button-hover` | `Button` (filled variants)                               | flat buttons next to raised cards, or the reverse        |
| `--input-radius`                           | `--corner-md`                      | `rounded-input`                        | `TextField`, `NumberField`, `Select` trigger             | fields that look different from buttons                  |
| `--input-height`                           | 2.75rem (44 px)                    | `min-h-input`                          | same                                                     | goes with a larger `--button-height`                     |
| `--input-padding-x`                        | 0.75rem                            | `px-input`                             | same                                                     | goes with the height                                     |
| `--input-border-width`                     | 1px                                | `border-input`                         | same                                                     | heavier field outlines for low vision                    |
| `--card-radius`                            | `--corner-lg`                      | `rounded-card`                         | `Card`                                                   | surfaces shaped apart from controls                      |
| `--card-border-width`                      | 1px                                | `border-card`                          | `Card`                                                   | outlined instead of shadowed cards                       |
| `--card-shadow`                            | `--elevation-sm`                   | `shadow-card`                          | `Card`                                                   | flat or raised cards                                     |
| `--dialog-radius`, `--dialog-shadow`       | `--corner-lg`, `--elevation-lg`    | `rounded-dialog`, `shadow-dialog`      | `Dialog`, and so `ConfirmDialog` and the `AppShell` menu | windows that stand out from the cards behind them        |
| `--popover-radius`, `--popover-shadow`     | `--corner-md`, `--elevation-lg`    | `rounded-popover`, `shadow-popover`    | `Select` list                                            | the same for the open list                               |
| `--alert-radius`                           | `--corner-md`                      | `rounded-alert`                        | `Alert`                                                  | banners shaped apart from cards                          |
| `--toast-radius`, `--toast-shadow`         | `--corner-md`, `--elevation-md`    | `rounded-toast`, `shadow-toast`        | `Toast`                                                  | floating messages                                        |
| `--pill-radius`                            | `--corner-lg`                      | `rounded-pill`                         | `Pill`                                                   | round or square status chips                             |

- Components without their own variables (`Badge`, `Checkbox`, `Switch`, `Tabs`, …) use the shared tokens, so a theme
  still restyles them through `--corner-*`, `--elevation-*` and the colours.
- The `Select` trigger has the field look and the `Disclosure` heading trigger has its own; neither follows
  `--button-*`.
- There are no component colours: a colour needs its contrast pair in `theme.test.js`. If a component ever needs one,
  name it `--color-<component>-<part>`, default it to a role and add its pairs to the test in the same change.
- To add a variable: declare it in the `:where(:root, [data-theme])` rule of `styles.css`, map it to a utility in
  `@theme inline`, use that utility only in the owning component, and add a row here with the reason.
  `theme.test.js` checks the first three. Never put a `var()` in plain `@theme`: it would be resolved on `:root`, out
  of reach of a theme on a subtree.

## Themes

Colours follow the system light/dark setting; `data-color-scheme="light|dark"` forces one for a subtree.
`useColorScheme()` stores only an explicit light or dark choice per device (`t1scout.colorScheme`).
Choosing the system setting removes the key. If storage is blocked, changes last for this page only.
Only `public/color-scheme.js` sets the initial scheme on `html`, before paint; the hook applies changes
from the user and other tabs.

The default theme's values are in `src/styles.css`. Earlier design directions
([docs/design/README.md](../../../docs/design/README.md)) live in `src/catalog/directions.css`, imported only by the
development catalog and shown with its "Theme" switch (`?theme=signal`). They are not product themes and never reach
a production build. `src/catalog/example-theme.css` (also catalog only) has an example theme that changes shape and colours, and
`round-buttons`, which changes only `--button-radius`. Compare them on the `ThemeSample` prototype.

A theme overrides `--color-*`, `--corner-*`, `--elevation-*` and component variables, never the Tailwind keys
(`--radius-*`, `--shadow-*`), which only point at them. A flat theme sets a shadow to `0 0 #0000`, never `none`.

To restyle one kind of component, override its variable:

```css
@layer theme {
  :root[data-theme='round-buttons'],
  [data-theme='round-buttons'] {
    --button-radius: 9999px;
  }
}
```

To add a theme (high contrast, colour-vision friendly, …):

1. In `src/styles.css`, add a block in `@layer theme` (so the `prefers-contrast` block still wins) that overrides only
   what changes, colours as `light-dark(oklch(<light>), oklch(<dark>))`:
   ```css
   @layer theme {
     :root[data-theme='high-contrast'],
     [data-theme='high-contrast'] {
       --color-muted: light-dark(oklch(0.21 0.02 260), oklch(0.96 0.005 260));
       --input-border-width: 2px;
     }
   }
   ```
   Component border widths are at least 1px (forced colours remove shadows, so the border keeps the edge) and control
   heights at least 2.75rem. Invalid fields always have a 2px border: with a 2px or thicker `--input-border-width`
   only the danger colour and the error text mark them.
2. Select it with `data-theme="<name>"` on `<html>` (or a media query, like the `prefers-contrast` block). A subtree
   works too, but dialogs, toasts and open `Select` lists are rendered at the end of `<body>` and follow the theme on
   `<html>`. Themes inside other themes are not supported.
3. Run `mise run test:web`: `theme.test.js` checks the new block's contrast, gamut and glucose colour
   separation like the default theme. No component changes.
