# Design: directions, task flows and principles

This is the design record for the t1scout UI (issue #515). It says who the screens are for, what the main tasks
are and how few steps each takes, how navigation works on a phone and on a desktop, which visual directions
were tried, which one is recommended and why, and the rules every later screen follows.

The three directions are working prototypes in the development catalog (`pnpm dev`, then `/dev/components`,
"Design direction" switch). The recommended one, **Calm**, is the default theme in `web/src/styles.css`. The
maintainer picks the final direction on the issue; a different pick is a follow-up change.

- [Who it is for](#who-it-is-for)
- [Research notes](#research-notes)
- [Tasks and flows](#tasks-and-flows)
- [Navigation](#navigation)
- [What each screen puts first](#what-each-screen-puts-first)
- [The three directions](#the-three-directions)
- [Recommendation: Calm](#recommendation-calm)
- [Principles for every screen](#principles-for-every-screen)
- [Component gaps](#component-gaps)
- [Variables for #514](#variables-for-514)
- [Screenshots](#screenshots)

## Who it is for

One person with diabetes (or a parent or partner) running their own server. They look at the current value
many times a day, mostly on a phone, often for a second or two, sometimes at night with dark-adapted eyes and
sometimes during a low, when reading and fine motor control are worse. Some have low vision, a colour-vision
deficiency or use a screen reader. A value read wrongly can lead to a wrong dose, so **looks never win over
reading a value correctly**.

<!-- RESEARCH -->

## Tasks and flows

Steps count taps or key presses from the start point to done. "Glucose" is the main screen
(`/`, called Dashboard in the current navigation).

| Task | Start | Steps | Target |
| --- | --- | --- | --- |
| See the current glucose and trend | app opened | 0 | first thing on the main screen, above the fold at 320 px |
| Understand the last hours | Glucose | 0 for 3 h, 1 to change the span | chart on the main screen |
| Log a treatment | Glucose or Treatments | 3 (4 with another event type) | no more than 4 |
| React to an alarm | any screen | 1 | actions on the alarm itself |
| Read a report | any screen | 2 (3 to change the period) | last used period kept |
| Change a setting | any screen | 2–3 | switches apply at once; forms have Save |

### See the current glucose and trend (0 steps)

Opening the app shows the current value in large type, with its unit, its range in words and a symbol, the
trend arrow, the change over 5 minutes ("−4 mg/dL in 5 minutes") and the age ("2 minutes ago"). On a 320 px
phone it is the first block under the page title. When the value is old it turns into a stale value: grey,
marked stale in words, with its age, and **the trend arrow and the change are left out**, so an old arrow is
never read as the present direction. With no readings at all it says "No reading" and a warning says that no
data has arrived. Prototype states: `default`, `stale`, `no-data`.

### Understand the last hours (0–1 steps)

The chart under the current value shows the last 3 hours of a loaded day, with treatments under it and the
night shaded. The summary beside it states the time range, the number of readings, the last, lowest and
highest values with their ranges, and the time in each range, as text. "24 hours" or "14 days" is one tap;
zoom and move are buttons (not only gestures), and the readings and treatments are in tables behind a
disclosure.

### Log a treatment (3 steps, 4 with another event type)

1. "Add treatment" (the primary action of the Glucose and Treatments screens; from Reports or Settings one more
   tap to get there).
2. Type the amount (carbs in g and/or insulin in U). **Amount fields always start empty: a dose is never
   prefilled.**
3. Save.

The event type starts at "Meal bolus" (carbs and insulin); choosing another one (correction bolus, carbs only,
note, site change, …) is one more step. "When" defaults to "Now"; an exact earlier time needs a date and time
field (see [component gaps](#component-gaps)). Meter glucose is optional and entered in the display unit. On a
phone the form will open in a `Sheet` (#517); the prototype shows it inline in a card.

### React to an alarm (1 step)

An alarm is a banner at the top of every screen. It says what is wrong in words, with the value, unit and trend
("2.7 mmol/L and falling. Eat fast-acting carbs now."), and has **Acknowledge** and **Snooze 15 minutes** on the
banner itself: one tap, no navigation. Prototype state: `urgent-low` (in mmol/L).

### Read a report (2 steps)

Reports → a report. The period is kept from the last visit ("Last 14 days" by default, the consensus minimum),
and changing it is one more step. The first report shows time in the five ranges as a table: each range's
limits with the unit, its share, and the consensus target **as text**, then the average glucose, GMI,
variability (CV) and sensor data received, then the 14-day chart and a day-by-day table.

### Change a setting (2–3 steps)

Settings → section → control. Switches and choices apply at once; a form (alarm limits) has Save. The glucose
unit choice changes every value on the page, including the alarm limits. The legacy API secret warning stays at
the top until the secret is replaced.

## Navigation

Four destinations, the ones the app already has: **Glucose** (Dashboard), **Treatments**, **Reports**,
**Settings**.

- **Desktop (≥ 1024 px):** the existing `AppShell` sidebar with the four destinations and the light/dark
  choice. The current page is marked by a bar and weight, and for screen readers with `aria-current`.
- **Phone:** the recommendation is a **bottom navigation bar with the four destinations** instead of today's
  menu button. Hidden navigation costs a tap every time and hides where you can go (see the research notes). It
  is a change to `AppShell` built on `NavigationList` (#518, horizontal variant), so it is a recommendation
  here; the prototypes use today's `AppShell`.
- **"Add treatment"** is the primary action of Glucose and Treatments, not a global button, so the
  main screen stays calm and the action is where the data is.
- Settings sections and the list of reports use `NavigationList` (#518). Details (a treatment, a day) and the
  add form open in a `Sheet` (#517) on phones and beside the list on desktops.

## What each screen puts first

| Screen | First | Then | Behind a tap or disclosure |
| --- | --- | --- | --- |
| Glucose | current value, range, trend, change, age; an alarm above it | chart of the last hours with its text summary; insulin and carbs on board, pump battery, sensor age | readings and treatments tables; 24 h / 14 days; the last 24 hours summary below |
| Treatments | "Add treatment" form (empty amounts) | today's list and totals | older days, filters, detail of one treatment |
| Report | time in ranges with targets, average, GMI, CV, data received | the 14-day chart | the day-by-day table, readings table, other reports |
| Settings | the legacy-secret warning while it applies; display (unit, clock) | alarm limits and stale time (form with Save) | Nightscout app switches, with a description each |

## The three directions

All three use the same screens and the same catalog components; only theme variables differ. Type is Inter
(bundled, nothing loaded from third parties) in all three; a second typeface would need a new dependency.

| | Calm (recommended) | Signal | Warm |
| --- | --- | --- | --- |
| Idea | quiet and clinical-neutral: colour is left for the glucose state | maximum ink and flat: built for a glance and for the night | paper-like and friendly: the least clinical |
| Surfaces | cool neutral (hue 250) | pure white / near black, strongest text and borders | warm neutral (hue 85 light, 55 dark) |
| Primary | blue (hue 255) | deep blue (hue 262) | indigo (hue 275) |
| Accent (carbs in the chart) | slate cyan (hue 225) | hue 225 | hue 230 |
| Radius sm / md / lg | 0.375 / 0.625 / 1 rem | 0.125 / 0.25 / 0.375 rem | 0.5 / 0.875 / 1.25 rem |
| Shadows | soft | none (borders separate) | larger, warmer, softer |
| Weights medium / semibold | 500 / 600 | 600 / 700 | 500 / 600 |
| Largest size (`text-3xl`, the current value) | 2.25 rem | 3 rem | 2.75 rem |
| Spacing unit | 0.25 rem | 0.25 rem | 0.275 rem (roomier) |
| Chart | range colours, muted grid, soft band | same order, darkest/lightest | same order, warm surfaces |

Shared rules:

- The glucose colours keep the same hue order in every direction (red, orange, green-teal, amber, magenta;
  stale grey), so switching themes never means relearning them. Only lightness and chroma move, to keep 4.5:1
  on both surfaces and 3:1 over the chart's band and night shading.
- Primary and accent never sit in a glucose hue (no green, teal, amber, red or magenta primary); the theme
  test checks they stay apart from every glucose colour and from each other.
- The spacing unit never drops below 0.25 rem, so touch targets stay at least 44 px (Signal is dense through
  type and shape, not smaller targets).
- Line width, mark size and band transparency of the chart are constants today, so they are the same in all
  three ([#514](#variables-for-514) would make them variables).

Every direction passes `web/theme.test.js` alone and with `prefers-contrast: more`, light and dark: AA contrast
for every pair the UI draws, sRGB gamut, focus rings, glucose colours apart under protan, deutan and tritan
simulation, chart lines over the band and the night shading, and primary/accent apart from the glucose colours.
axe checks contrast again on the real screens of every direction in both schemes.

### Calm

Cool neutral surfaces, one blue primary, medium radius, soft shadows. Nothing competes with the glucose value:
the only strong colours on the main screen are the value and the chart. Closest to a medical device without
looking cold.

### Signal

White or near-black surfaces, square corners, no shadows, heavier weights and the biggest current value
(3 rem). The most legible at a distance and in the dark, and the strongest text and border contrast. It looks
the most technical, and heavier weights everywhere make long pages (reports, settings) feel dense.

### Warm

Warm off-white (or warm dark brown) surfaces, indigo primary, large radius, deep soft shadows, a slightly bigger
spacing unit. The friendliest and least clinical. The warm surfaces sit close to the amber "high" and orange
"low" hues, so those had to be darkened; the roomier spacing makes pages longer on phones.

## Recommendation: Calm

Calm is recommended and is the default theme.

1. **The value wins.** Neutral surfaces and a single blue primary leave colour for the glucose state, so the
   eye goes to the value and the chart first. In Warm the surfaces sit close to the amber/orange glucose hues; in
   Signal the heavy weights make everything shout equally.
2. **It reads well in both schemes without extremes.** Signal's pure white and near black give the most
   contrast but also the most glare at night and the harshest light mode; Calm keeps AA with margin in both.
3. **Long screens stay easy.** Reports and settings are long on a phone. Calm's medium density keeps them shorter
   than Warm and lighter than Signal.
4. **Closest to what exists.** It is a re-tune of the current tokens (same hues for glucose and status), so every
   existing component and spec keeps working, and the PWA icons only change shade.
5. **Signal's best idea is kept as a variable.** A bigger current value helps at a glance; #514 should add a
   size for it, so Calm can use Signal's number without Signal's weight everywhere.

### Theme values (Calm)

These are the values in `web/src/styles.css` (`@theme`); `light-dark(<light>, <dark>)`, all `oklch`.

| Token | Light | Dark |
| --- | --- | --- |
| `surface` | `0.972 0.005 250` | `0.17 0.012 250` |
| `surface-raised` | `1 0 0` | `0.22 0.014 250` |
| `on-surface` | `0.2 0.02 250` | `0.96 0.005 250` |
| `muted` | `0.44 0.02 250` | `0.77 0.015 250` |
| `border` | `0.58 0.015 250` | `0.56 0.015 250` |
| `focus-ring` | `0.5 0.16 255` | `0.78 0.1 255` |
| `scrim` | `0.15 0.01 250 / 0.45` | `0.05 0.01 250 / 0.65` |
| `primary` / `on-primary` | `0.46 0.15 255` / `1 0 0` | `0.79 0.1 255` / `0.18 0.03 255` |
| `secondary` / `on-secondary` | `0.42 0.03 250` / `1 0 0` | `0.83 0.03 250` / `0.18 0.01 250` |
| `accent` / `on-accent` | `0.45 0.08 225` / `1 0 0` | `0.8 0.07 225` / `0.18 0.03 225` |
| `danger` / `on-danger` | `0.5 0.19 27` / `1 0 0` | `0.75 0.15 25` / `0.18 0.03 25` |
| `warning` / `on-warning` | `0.83 0.15 80` / `0.22 0.03 80` | `0.83 0.14 80` / `0.2 0.03 80` |
| `success` / `on-success` | `0.5 0.085 180` / `1 0 0` | `0.8 0.11 180` / `0.18 0.03 180` |
| `glucose-urgent-low` | `0.39 0.15 22` | `0.65 0.17 20` |
| `glucose-low` | `0.55 0.12 40` | `0.8 0.11 40` |
| `glucose-in-range` | `0.53 0.11 167` | `0.9 0.13 189` |
| `glucose-high` | `0.47 0.1 80` | `0.91 0.18 100` |
| `glucose-urgent-high` | `0.53 0.23 341` | `0.65 0.19 310` |
| `stale` | `0.49 0.01 250` | `0.7 0.01 250` |

Shape and type: radius `0.375rem` / `0.625rem` / `1rem` (sm / md / lg); shadows
`--elevation-sm: 0 1px 2px 0 oklch(0.2 0.03 250 / 0.08)`, `md` and `lg` as in `styles.css`; Inter with weights
400 / 500 / 600; sizes from `0.875rem` to `2.25rem`; Tailwind's default spacing unit (0.25 rem). The Signal and
Warm values are in `web/src/catalog/directions.css`.

## Principles for every screen

1. **WCAG 2.2 AA in light and dark.** 4.5:1 for text, 3:1 for large text, icons, borders of controls and chart
   marks; reflow at 320 px without horizontal scrolling; targets at least 44 px; every page has a `main`
   landmark and one `h1`.
2. **A glucose range is never shown by colour alone.** Every value has its range in words or a symbol from the
   marks set; the chart uses shape plus colour; tables carry the same data as text.
3. **Stale and missing data is always obvious.** An old value is grey, says "stale" and its age; its trend arrow
   and change are not shown. No data is never an empty success: it says no data has arrived. The age of the
   last reading is on the main screen at all times.
4. **mg/dL and mmol/L everywhere.** Every value, limit and axis goes through the shared formatter with its unit;
   nothing assumes mg/dL. Limits convert with the unit choice.
5. **Current value first.** On the main screen the value, range, trend, change and age come before anything
   else, above the fold at 320 px.
6. **Actions where the data is.** An alarm carries its own actions; "Add treatment" sits on Glucose and
   Treatments.
7. **A dose is never prefilled.** Amount fields start empty; forms do not guess insulin.
8. **Calm by default, loud when it matters.** Neutral surfaces and one primary; strong colour is for glucose
   state, alarms and errors.
9. **Numbers people act on are big and plain.** Tabular figures, unit next to the number, no decoration on the
   value.
10. **Only the theme's tokens.** Screens assemble catalog components; styling comes from theme variables, so a
    direction change is a theme change.

## Component gaps

Going through the planned screens (M5 #195–#200 and #512, M7 #216–#227, M8 #232–#239) and building the
prototypes, these catalog components are missing. Each needs its own issue (drafted, not yet opened):

| Component | Needed by | Built on |
| --- | --- | --- |
| `Stack`, `Grid` (layout) | every page (pages may not style elements) | plain HTML, theme spacing |
| `TextArea` | #219 notes, #218 | React Aria `TextField` + `TextArea` |
| `DateTimeField` | #219 event time, #199 filter | React Aria `DateField` / `TimeField` |
| `DateRangePicker` | #232 report period, #199 | React Aria `DateRangePicker`, `RangeCalendar` |
| `SegmentedControl` | #232 period presets, #218 filter, #217 span | React Aria `ToggleButtonGroup` |
| `SearchField` | #199, #218 | React Aria `SearchField` |
| `Pagination` | #199, #218, #238 | `Button`, `nav` landmark |
| `Menu` | #223 snooze durations, #197 and #218 row actions | React Aria `MenuTrigger`, `Menu`, `Popover` |
| `Steps` | #512, #196, #200 | ordered list, `aria-current="step"` |
| `DescriptionList` | #218 detail, #227, #197 | `dl` |
| `Stat` | #234, #235, #221, #222 | semantic HTML, `GlucoseValue` |
| `RangeBar` (time in range) | #234, #235, #217 | SVG, `Marks/`, matching table |
| `PercentileChart` (AGP) | #236, #237 | `Chart/` (uPlot) |
| `AlarmBanner` | #223, #216 | `ToneMessage/`, `Button`, live region |
| `CopyField` | #197 token shown once, #200 | `TextField`, Clipboard API |

Already covered by issues: `Sheet` (#517), `NavigationList` (#518, also for the phone bottom bar).

Considered and not needed now: `Tooltip` (hover-only help does not work on phones; the chart has its own
readout), a standalone `Popover` (details open in `Sheet`), combobox and multi-select (no planned screen needs
them).

### What the prototypes showed

- **Alarm actions:** a secondary button on the danger fill has weak edge contrast; `AlarmBanner` needs its own
  action style.
- **Wide tables on phones:** at 320 px the time-in-range and day-by-day tables scroll sideways inside their card
  (allowed for data tables by WCAG 1.4.10, but the share column is out of sight). The report should lead with
  `RangeBar` and `Stat` on phones and keep the tables below, or show fewer columns.
- **14 days of readings on a phone:** the 14-day line becomes a solid block at 320 px. On phones the report
  should show the AGP (`PercentileChart`) or the time-in-range bar instead of the raw line; the raw line stays
  useful on desktops and when zoomed in.

## Variables for #514

#514 (component-level CSS variables) is not merged, so the directions use only the shared theme variables. To
express them fully, #514 should add these per-component variables, each defaulting to the shared token:

| Variable (suggested) | Calm | Signal | Warm |
| --- | --- | --- | --- |
| current glucose size and weight (separate from `text-3xl`, which is also the page title size) | 3 rem, 600 | 3 rem, 700 | 2.75 rem, 600 |
| button radius, height | `radius-md`, 44 px | `radius-sm`, 44 px | `radius-full`, 48 px |
| card radius, shadow, border width | `radius-lg`, `elevation-sm`, 1 px | `radius-md`, none, 1 px | `radius-lg`, `elevation-md`, 0 |
| input radius, border width | `radius-md`, 1 px | `radius-sm`, 2 px | `radius-md`, 1 px |
| pill radius | `radius-full` | `radius-sm` | `radius-full` |
| dialog / sheet radius | `radius-lg` | `radius-md` | `radius-lg` |
| navigation item radius, current-item indicator | `radius-md`, bar | `radius-sm`, bar + bold | `radius-full`, filled |
| chart line width, mark size | 2 px, 6 px | 3 px, 7 px | 2 px, 6 px |
| chart band and night alpha, grid colour | today's | stronger band, `border` grid | softer band, `muted` grid |

## Screenshots

Every direction × screen × phone/desktop × light/dark, plus the Glucose states, are in
[screenshots/](screenshots/), named `<direction>-<screen>-<phone|desktop>-<light|dark>.png` (and
`calm-glucose-<state>-phone-dark.png`). Phone is 320 px wide and desktop 1280 px, both full page.

### Regenerating the screenshots

The pictures come from the prototype specs (`web/src/catalog/prototypes/Prototypes.test.tsx`), which also run
axe on every direction and scheme. From `web/`:

```bash
pnpm exec vitest run src/catalog/prototypes
S=test-results/screenshots; D=../docs/design/screenshots
for inst in desktop-light:desktop phone-dark:phone; do
  for f in "$S/${inst%%:*}"/src/catalog/prototypes/Prototypes.test.tsx/every-direction-and-screen-*-1.png; do
    n=$(basename "$f" -1.png); n=${n#every-direction-and-screen-}
    cp "$f" "$D/${n%-*}-${inst##*:}-${n##*-}.png"
  done
done
P=$S/phone-dark/src/catalog/prototypes/Prototypes.test.tsx
for st in urgent-low stale no-data; do cp "$P"/Glucose-screen-"$st"-*-1.png "$D/calm-glucose-$st-phone-dark.png"; done
```
