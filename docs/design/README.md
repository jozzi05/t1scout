# Design: directions, task flows and principles

This is the design record for the t1scout UI (issue #515). It says who the screens are for, what the main tasks
are and how few steps each takes, how navigation works on a phone and on a desktop, which visual directions
were tried, which one is recommended and why, and the rules every later screen follows.

The three directions are working prototypes in the development catalog (`pnpm dev`, then `/dev/components`,
"Theme" switch). The recommended one, **Calm**, is the default theme in `web/src/styles.css`. The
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

## Research notes

Desk research (January 2027), ideas only: no product names, branding, assets or layouts are copied into the
UI. Every note links a page that was opened and says what the note claims; anything that could not be checked
was left out. Sources that were read through a mirror or an API are noted as such. Numbers in the section
headings are referenced by the "Ideas taken" list at the end.

### 1. Nightscout

- The top of the main screen shows the current time, the current glucose with how long ago it was read, the delta from the previous reading and a trend arrow. Optional "pills" add more data through plugins. [Nightscout: Discover](https://nightscout.github.io/nightscout/discover/)
- The middle chart shows recent glucose with a window you can pick (2, 3, 4, 6, 12, 24 or 48 hours), plus faint forecast dots. A bottom strip shows the last 48 hours and lets you browse older data. [Nightscout: Discover](https://nightscout.github.io/nightscout/discover/)
- Stale data: the Clock view turns the background grey and strikes through the value when the reading is older than a set age (10 minutes by default). The Clock and Color views show the age only when the reading is over 13 minutes old. [Nightscout: Discover](https://nightscout.github.io/nightscout/discover/)
- There are four glucose alarms: urgent high, high, low and urgent low, set by `BG_HIGH`, `BG_TARGET_TOP`, `BG_TARGET_BOTTOM` and `BG_LOW`. Each can be switched on or off, and users can override the defaults per browser. [Nightscout: Configuration variables](https://nightscout.github.io/nightscout/setup_variables/)
- A stale-data alarm warns when no reading has arrived for a while. It has a warning level and an urgent level (15 and 30 minutes by default). Each alarm has its own snooze length in minutes. [Nightscout: Configuration variables](https://nightscout.github.io/nightscout/setup_variables/)
- Treatment entry (Careportal) is a plugin. You unlock it with the API secret via the lock icon, then log a treatment with the `+` icon. [Nightscout: Configuration variables](https://nightscout.github.io/nightscout/setup_variables/)

### 2. Dexcom (G7, Follow, Clarity)

- The G7 marks rapid change with double arrows on the reading. The high alert level shows as a yellow line on the trend graph. [Dexcom G7: How it works](https://www.dexcom.com/en-sg/g7-how-it-works)
- Urgent Low fires at or below 3.1 mmol/L (55 mg/dL) and cannot be turned off. Urgent Low Soon is predictive: it warns about 20 minutes before the reading is expected to reach that level. [Dexcom G7: How it works](https://www.dexcom.com/en-sg/g7-how-it-works), [How does the Urgent Low Soon alert work?](https://dexcom.com/en-us/faqs/how-does-the-urgent-low-soon-alert-work)
- Lost signal: the last reading stays on screen for 10.5 minutes. After that the display shows a dash ("—"), meaning no reading has been received, and then a Signal Loss message. [Why am I getting Signal Loss?](https://www.dexcom.com/faqs/why-am-i-getting-signal-loss)
- Follow: one person can share glucose data with up to 10 followers. Followers must turn on notifications, and they may stop getting values if the sharer's phone loses its connection. [Sharing with Followers](https://www.dexcom.com/en-us/faqs/follow/sharing-with-followers)
- Clarity reports time in range (70–180 mg/dL, as set by the international consensus), GMI as an estimate of lab A1C, and the AGP report. [Understanding Clarity](https://www.dexcom.com/en-us/faqs/clarity/understanding), [What is Time in Range?](https://www.dexcom.com/faqs/what-is-time-in-range)
- The AGP is a licensed, standardised report from the International Diabetes Center, with a standard set of data and graphs. [What is the AGP report?](https://www.dexcom.com/faqs/what-is-the-agp-report)

### 3. FreeStyle Libre and LibreView

- The Libre 3 app's home screen shows a reading that updates every minute in a coloured banner that tells you whether you are in range. A trend arrow shows the direction and speed of change. [FreeStyle Libre 3 app (Abbott, HCP)](https://pro.freestyle.abbott/uk-en/freestyle-portfolio/digital-health-solutions/freestyle-libre-3-app.html)
- The history graph can show 3, 6, 12 or 24 hours, with 12 as the default. [FreeStyle Libre 3 app (Abbott, HCP)](https://pro.freestyle.abbott/uk-en/freestyle-portfolio/digital-health-solutions/freestyle-libre-3-app.html)
- There are four alarms. Urgent Low is fixed at 55 mg/dL and cannot be turned off, only silenced for up to 6 hours. Low (default 70) and High (default 250) can be set and switched off. Signal Loss fires after 20 minutes with no data. [Common Libre alarm questions](https://www.freestyle.abbott/us-en/libre-living/common-libre-alarm-questions.html)
- LibreView reports: the AGP (statistics and targets, time in range, the AGP curve and daily profiles), Daily Patterns (average glucose with carbs and insulin), Weekly Summary (one glucose summary per day) and Glucose Pattern Insights. [LibreView (Abbott provider)](https://www.freestyleprovider.abbott/us-en/libreview.html)

### 4. Tidepool

- Basics: a summary of device use over the past three weeks. Daily: one day of meter, CGM, pump and note data together. Trends: glucose trends over 1, 2 or 4 weeks. [Tidepool Web](https://tidepool.org/web)
- The Basics view shows summary statistics on the left and calendar grids (boluses, site changes, basal events) on the right. Double-clicking a day opens that day in the Daily view. [Tidepool viz: Overview of features](https://developer.tidepool.org/viz/docs/FeatureOverview.html)
- The Daily view stacks horizontal "pools" that share one time axis: events and notes, glucose, bolus and carbs, then basal. Hovering shows the exact values. [Tidepool viz: Overview of features](https://developer.tidepool.org/viz/docs/FeatureOverview.html)
- The Device Settings view is a simple table of the current pump settings: basal schedules, sensitivity factors and carb ratios. [Tidepool viz: Overview of features](https://developer.tidepool.org/viz/docs/FeatureOverview.html)

### 5. Apple HIG and Material navigation

- Tab bars: "it's generally easier to navigate among fewer tabs". When space runs out, the last tab becomes "More", which makes hidden tabs harder to reach. If users pick their own tabs, aim for five or fewer by default. Apple states no hard limit of five on iPhone. [HIG: Tab bars](https://developer.apple.com/tutorials/data/design/human-interface-guidelines/tab-bars.json)
- Use a tab bar for navigation, not for actions. Keep it visible across sections, except when a modal covers it. [HIG: Tab bars](https://developer.apple.com/tutorials/data/design/human-interface-guidelines/tab-bars.json)
- Charts: "Make every chart in your app accessible". Give labels for each important element, write a summary of the chart's main message, and don't rely on colour alone. [HIG: Charts](https://developer.apple.com/tutorials/data/design/human-interface-guidelines/charts.json)
- Dark Mode: follow the system setting and avoid an app-only appearance setting. Keep contrast at 4.5:1 or more (aim for 7:1 for small text), and test both modes. [HIG: Dark Mode](https://developer.apple.com/tutorials/data/design/human-interface-guidelines/dark-mode.json)
- Dynamic Type: the layout must adapt to every text size, and multi-column layouts should drop columns at large sizes. The iOS default body size is 17 pt and the minimum is 11 pt. [HIG: Typography](https://developer.apple.com/tutorials/data/design/human-interface-guidelines/typography.json)
- Material 3: use a navigation bar for three to five destinations of equal importance in compact windows. Use a navigation rail in wider windows. A permanent drawer is an option for expanded windows. [Android: Navigation bar](https://developer.android.com/develop/ui/compose/components/navigation-bar), [Android: Build adaptive navigation](https://developer.android.com/develop/ui/compose/layouts/adaptive/build-adaptive-navigation)

### 6. Time in range consensus, AGP, GMI

- Ranges: very low <54 mg/dL (<3.0 mmol/L), low 54–69 (3.0–3.8), target 70–180, high 181–250 (10.1–13.9), very high >250 (>13.9). [Battelino et al. 2019, Diabetes Care (Europe PMC full text)](https://www.ebi.ac.uk/europepmc/webservices/rest/PMC6973648/fullTextXML)
- Targets for most adults with type 1 or 2: more than 70% in range, under 4% below 70, under 1% below 54, under 25% above 180, under 5% above 250. [Battelino et al. 2019](https://www.ebi.ac.uk/europepmc/webservices/rest/PMC6973648/fullTextXML)
- Data sufficiency: 14 days of data with the CGM active at least 70% of the time. Variability target: %CV ≤36%. [Battelino et al. 2019](https://www.ebi.ac.uk/europepmc/webservices/rest/PMC6973648/fullTextXML)
- The paper also converts targets into time per day, e.g. >70% is about 16 h 48 min and <1% below 54 is about 15 min. It calls the AGP the template most CGM makers have adopted. [Battelino et al. 2019](https://www.ebi.ac.uk/europepmc/webservices/rest/PMC6973648/fullTextXML)
- GMI (%) = 3.31 + 0.02392 × mean glucose (mg/dL). In mmol/mol: 12.71 + 4.70587 × mean glucose (mmol/L). [Bergenstal et al. 2018, Diabetes Care (Europe PMC full text)](https://www.ebi.ac.uk/europepmc/webservices/rest/PMC6196826/fullTextXML)
- Each LibreView AGP has statistics and targets, time in range, the AGP curve and daily glucose profiles. [LibreView (Abbott provider)](https://www.freestyleprovider.abbott/us-en/libreview.html)

### 7. WCAG 2.2

- 1.4.1 Use of Color (A): colour is not the only visual means of conveying information. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
- 1.4.3 Contrast (Minimum) (AA): text needs a contrast of 4.5:1, or 3:1 for large text. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
- 1.4.10 Reflow (AA): content works without loss at a width of 320 CSS px, with vertical scrolling only. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
- 1.4.11 Non-text Contrast (AA): UI components and the graphical objects needed to understand content need 3:1 against adjacent colours. [WCAG 2.2](https://www.w3.org/TR/WCAG22/)
- 2.5.8 Target Size (Minimum) (AA): pointer targets are at least 24 × 24 CSS px, with exceptions for spacing, equivalent, inline, user agent control and essential. [Understanding SC 2.5.8](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html)

### 8. Colour vision

- Okabe and Ito's Color Universal Design page names a palette built to stay distinguishable for people with colour-vision deficiency: orange, sky blue, bluish green, yellow, blue, vermilion, reddish purple, plus black or grey. [Color Universal Design (Okabe & Ito)](https://jfly.uni-koeln.de/color/)
- Hex values as used in common tools: #E69F00, #56B4E9, #009E73, #F0E442, #0072B2, #D55E00, #CC79A7, with #999999 or #000000 as the last colour. [colorblindr palettes.R](https://rdrr.io/github/clauswilke/colorblindr/src/R/palettes.R)
- Red-green colour blindness affects about 8% of Caucasian men (1 in 12), about 5% of Asian men and about 4% of African men. [Color Universal Design (Okabe & Ito)](https://jfly.uni-koeln.de/color/)

### 9. Light vs dark mode

- For people with normal vision, light mode (dark text on light) gives better performance most of the time, in both younger and older adults. [NN/g: Dark Mode vs. Light Mode](https://www.nngroup.com/articles/dark-mode/)
- Dark mode may help some people with cloudy ocular media such as cataracts, but the evidence is thin and old. [NN/g: Dark Mode vs. Light Mode](https://www.nngroup.com/articles/dark-mode/)
- NN/g advises against making dark mode the default, but strongly advises letting users switch to it, and using the operating system's dark-mode setting. [NN/g: Dark Mode vs. Light Mode](https://www.nngroup.com/articles/dark-mode/)

### 10. Hidden navigation

- On desktop, hidden navigation was used in 27% of cases, against 48% for visible and 50% for combo navigation. [NN/g: Hamburger Menus and Hidden Navigation Hurt UX Metrics](https://www.nngroup.com/articles/hamburger-menus/)
- On mobile, hidden navigation was used in 57% of cases, against 86% for combo. [NN/g: Hamburger Menus and Hidden Navigation Hurt UX Metrics](https://www.nngroup.com/articles/hamburger-menus/)
- Hiding navigation cut discoverability by more than 20%. Users rated tasks 21% harder than with visible navigation. Tasks took at least 39% longer on desktop and 15% longer on mobile. [NN/g: Hamburger Menus and Hidden Navigation Hurt UX Metrics](https://www.nngroup.com/articles/hamburger-menus/)
- The follow-up study found a small, easy-to-miss menu icon went with the lowest navigation use (44%). [NN/g: How to Make Navigation (Even a Hamburger) Discoverable on Mobile](https://www.nngroup.com/articles/find-navigation-mobile-even-hamburger/)

### 11. Oura (headline score plus cards)

- Oura shows daily 0–100 scores (Readiness, Sleep, Activity). Each score can be opened to show its contributors, and Readiness groups its contributors into Recovery, Sleep and Body Balance. [Oura: Readiness Score](https://ouraring.com/blog/readiness-score/)
- Scores and contributors share one set of bands: 85–100 Optimal, 70–84 Good, 60–69 Fair, 0–59 "Pay Attention". The sleep detail opens from a shortcut at the top of the Today tab. [Oura Member Care: Sleep Score](https://support.ouraring.com/hc/en-us/articles/360025445574)

### Ideas taken

1. Show the current value, trend arrow, delta and age first, readable at a glance. (1, 2, 3)
2. Stale data replaces the arrow: after a set age, dim or strike through the value, and show a dash plus "no data" text once there is no reading. (1, 2)
3. Give stale data two levels (warning, then urgent) that the user can tune, and a signal-loss alarm at about 20 minutes. (1, 3)
4. Urgent low can be snoozed but never switched off, and a predicted "urgent low soon" state gets its own label, not just a colour. (2, 3, 7)
5. Use a bottom tab bar on phones with ≤5 equal destinations, and a navigation rail on wide screens. Never hide the main navigation behind a menu icon. (5, 10)
6. The home chart has a window picker (3/6/12/24 hours), with 12 hours or less as the default. (1, 3)
7. Reports follow the AGP layout: statistics and targets, then the percentile curve, then daily profiles. Add Daily and Trends views like Tidepool's. (2, 3, 4, 6)
8. Time in range uses the five consensus bands with their targets, shown as a percent and as time per day. It warns when there is less than 14 days or less than 70% wear. (6)
9. Compute GMI with the published formula in both mg/dL and mmol/L, and keep %CV with a ≤36% target. (6)
10. Never signal glucose state by colour alone. Pair colour with text or shape, pick a CVD-safe palette (Okabe–Ito style) and meet 4.5:1 text and 3:1 chart contrast. (5, 7, 8)
11. Light theme by default, with dark mode following the system setting. Both are tested for contrast. (5, 9)
12. Use a headline summary with cards that open into their details. This fits a "today" summary (e.g. time in range) over detail views. (4, 11)
13. Layouts reflow to 320 CSS px and large text, with tap targets of at least 24 × 24 px. Charts get a text summary for screen readers. (5, 7)

What t1scout takes, and where it differs:

- The main screen follows ideas 1 and 2 (value, trend, change, age first; stale replaces the arrow).
- Navigation follows idea 5 (bottom bar on phones, sidebar on desktops; see [Navigation](#navigation)).
- Reports follow ideas 7–9, and the consensus ranges and targets are in the Report prototype.
- Light/dark follows idea 11 for the default (the system setting). It differs from the HIG advice against an
  app-only setting: the app also offers an explicit light or dark choice, because people check it at night on
  shared or work devices whose system setting they cannot change, and the shell already has the choice.
- Targets are 44 px, stricter than the 24 px WCAG minimum, because people use the app during a low.


## Tasks and flows

Steps count taps or key presses from the start point to done; filling one field (focus it and type the number)
counts as one step. "Glucose" is the main screen
(`/`, called Dashboard in the current navigation).

| Task | Start | Steps | Target |
| --- | --- | --- | --- |
| See the current glucose and trend | app opened | 0 | first thing on the main screen, above the fold at 320 px |
| Understand the last hours | Glucose | 0 for 3 h, 1 to change the span | chart on the main screen |
| Log a treatment | Glucose or Treatments | 3 for one amount; +1 for a second amount or another event type | no more than 4 for a meal bolus |
| React to an alarm | any screen | 1 | actions on the alarm itself |
| Read a report | any screen | 2 (3 to change the period) | last used period kept |
| Change a setting | any screen | 2–3 | switches apply at once; forms have Save |

### See the current glucose and trend (0 steps)

Opening the app shows the current value in large type, with its unit, its range in words and a symbol, the
trend arrow, the change over 5 minutes ("-4 mg/dL in 5 minutes") and the age ("2 minutes ago"). On a 320 px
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

### Log a treatment (3 steps; one more for a second amount or another event type)

1. "Add treatment" (the primary action of the Glucose and Treatments screens; from Reports or Settings one more
   tap to get there).
2. Type the amount (carbs in g or insulin in U; the form opens with the first amount field focused). A meal
   bolus with both amounts is one more step. **Amount fields always start empty: a dose is never
   prefilled.**
3. Save.

The event type starts at "Meal bolus" (carbs and insulin); choosing another one (correction bolus, carbs only,
note, site change, …) is one more step. "When" defaults to "Now"; an exact earlier time needs a date and time
field (see [component gaps](#component-gaps)). For comparison, Nightscout first needs the Careportal unlocked with the API secret (the lock
icon), then the `+` icon opens the form (research note 1); t1scout signs in once and shows the action on the screen. Meter glucose is optional and entered in the display unit. On a
phone the form will open in a `Sheet` (#517); the prototype shows it inline in a card.

### React to an alarm (1 step)

An alarm is a banner at the top of every screen. It says what is wrong in words, with the value, unit and trend
("2.7 mmol/L and falling, read 2 minutes ago. Eat fast-acting carbs now."), and has **Acknowledge** and **Snooze 15 minutes** on the
banner itself: one tap, no navigation. Urgent low can be snoozed but not switched off, as in the devices
(research notes 2 and 3). Prototype state: `urgent-low` (in mmol/L).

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
| Glucose | current value, range, trend, change, age; an alarm above it | chart of the last hours with its text summary; insulin and carbs on board, pump battery, sensor age; the last 24 hours summary below | readings and treatments tables; 24 h / 14 days |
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
| `Link` button style (`variant="button"`) | #216/#217 "Add treatment", #200, #512 | React Aria `Link`, `Button` styles |

Already covered by issues: `Sheet` (#517), `NavigationList` (#518, also for the phone bottom bar).

Considered and not needed now: `Tooltip` (hover-only help does not work on phones; the chart has its own
readout), a standalone `Popover` (details open in `Sheet`), combobox and multi-select (no planned screen needs
them).

### What the prototypes showed

- **Alarm actions:** a secondary button on the danger fill has weak edge contrast; `AlarmBanner` needs its own
  action style.
- **Primary action as a link:** "Add treatment" navigates, so it is a `Link`, and the catalog `Link` has only
  inline and navigation styles; as a primary action it looks too minor. A button-styled link is needed.
- **Wide tables on phones:** at 320 px the time-in-range, day-by-day and Treatments tables scroll sideways inside
  their card (allowed for data tables by WCAG 1.4.10, but the share and insulin columns are out of sight). The report should lead with
  `RangeBar` and `Stat` on phones and keep the tables below, or show fewer columns.
- **14 days of readings on a phone:** the 14-day line becomes a solid block at 320 px. On phones the report
  should show the AGP (`PercentileChart`) or the time-in-range bar instead of the raw line; the raw line stays
  useful on desktops and when zoomed in.

## Variables for #514

The table records what the directions asked #514 (component-level CSS variables) for. #514 added the radius, height,
border width and shadow variables of buttons, inputs, cards, dialogs and pills, among others
([the list](../../web/src/components/README.md#component-variables)); the directions themselves still use only the
shared theme variables. Not added, because they need more than a shape variable: the current glucose size and
weight, navigation items and the chart. The catalog's theme switch also offers an example theme and a round-buttons
demo: they show how the variables work and are not directions.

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
