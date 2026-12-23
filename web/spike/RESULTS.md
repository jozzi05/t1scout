# Interactive chart spike (#302): results

Follow-up to the first chart spike, which did not test interaction. Candidates: **Apache ECharts 6.1.0**
(canvas renderer, tree-shaken `echarts/core`), **uPlot 1.6.32** and **Recharts 3.11.3**. All data is generated
(seeded, 14 days × 5 min = 4032 readings); every chart has all 4032 loaded and starts at the latest 24 h.

**Recharts:** zoom and pan (`ZoomAndPan`, `useZoom`, Brush zoom mode) are on the Recharts main branch but in no
published version. The newest prerelease, `3.11.0-canary.10`, has only internal zoom state and exports no zoom
API. So Recharts here is the latest release, 3.11.3, with its built-in **Brush** as "what you get today". Wheel,
drag and pinch for Recharts use the same custom gesture code (`gestures.ts`) as uPlot. Every gesture frame
re-renders the SVG chart through React.

Raw numbers: [measurements.json](measurements.json). Script: [measure.mjs](measure.mjs).

## Results

Medians of 5 runs per scenario (after 1 discarded run). Frame times are intervals between animation frames:
16.7 ms means 60 fps. Second round: every chart now has a range slider, uPlot has the polished clean style, and
each library has a Fancy style (`?style=fancy`). The clean rows are the baseline.

### Clean style

| Profile       | Library  | Pan frame p50 / p95 / max (ms) | Pan dropped | Pan updates/s | Zoom frame p50 / p95 / max (ms) | Zoom dropped | Zoom updates/s | Tooltip median / p95 (ms) | Tap INP median / max (ms) | Added gzip (KB) |
| ------------- | -------- | ------------------------------ | ----------- | ------------- | ------------------------------- | ------------ | -------------- | ------------------------- | ------------------------- | --------------- |
| desktop       | ECharts  | 16.7 / 16.8 / 16.8             | 0           | 51            | 16.7 / 16.7 / 16.8              | 0            | 18             | 15.3 / 15.8               | not measured              | 192.8           |
| desktop       | uPlot    | 16.7 / 16.8 / 16.8             | 0           | 51            | 16.7 / 16.7 / 16.8              | 0            | 18             | 14.3 / 15.2               | not measured              | 27.5            |
| desktop       | Recharts | 16.7 / 16.7 / 16.8             | 0           | 51            | 16.7 / 16.7 / 16.8              | 0            | 18             | 28.7 / 29.8               | not measured              | 125.5           |
| phone, 4× CPU | ECharts  | 16.7 / 50.0 / 50.1             | 26          | 20            | 16.7 / 66.7 / 83.3              | 42           | 14             | 43.4 / 51.7 ¹             | 56 / 72                   | 192.8           |
| phone, 4× CPU | uPlot ²  | 16.7 / 16.7 / 16.8             | 0           | 46            | 16.7 / 33.3 / 33.4              | 7            | 35             | 24.9 / 26.3               | 32 / 32                   | 27.5            |
| phone, 4× CPU | Recharts | 16.7 / 83.3 / 116.7            | 37          | 11            | 16.7 / 116.6 / 133.4            | 34           | 12             | 48.8 / 50.6               | 40 / 48                   | 125.5           |

Compared with the first round (same method):

- ECharts and Recharts are within run-to-run noise of their first-round numbers.
- uPlot: pan is still 0 dropped frames. Pinch went from 2 to 7 dropped frames. The cause is the new soft gradient
  fill under the line. In a 3-run check on the phone profile, the same build without the fill dropped 1 frame in the
  pinch (10 with it) and 0 in the slider drag (9 with it). Production can drop the fill, or skip it while a gesture
  runs.
- Added gzip grew: ECharts +10 KB (visualMap and effectScatter for the fancy style), uPlot +3 KB (slider and
  styles), Recharts +6 KB.

¹ ECharts keeps its tooltip open after a tap outside the chart, so on the phone this measures moving the open
tooltip to a new point, not opening it.
² The phone uPlot rows come from a separate rerun (`LIBS=uplot PROFILES=phone`). In the full run that block was
disturbed: its tooltip median was 40 ms, against 25 ms in two separate reruns. Both are in measurements.json.

### Range sliders (window drag and grip resize)

From a 3-day window at the end of the data: drag the window body, or its left grip, 15 % of the slider's width to
the left (60 moves over 1 s; mouse on desktop, one finger on the phone). Each run checks that the start moved about 50.4 h
(15 % of 14 days) and that the span (body drag) or the end (grip drag) stayed the same. All runs did, in all three
libraries. Recharts' Brush moved 50.7 h on desktop and 52.4 h on the phone: it snaps to whole readings.

| Profile       | Library             | Style | Move p50 / p95 / max (ms) | Move dropped | Move updates/s | Grip p50 / p95 / max (ms) | Grip dropped | Grip updates/s |
| ------------- | ------------------- | ----- | ------------------------- | ------------ | -------------- | ------------------------- | ------------ | -------------- |
| desktop       | ECharts slider      | clean | 16.7 / 16.8 / 16.8        | 0            | 52             | 16.7 / 16.8 / 16.8        | 0            | 52             |
| desktop       | uPlot slider (ours) | clean | 16.7 / 16.8 / 16.8        | 0            | 52             | 16.7 / 16.7 / 16.8        | 0            | 52             |
| desktop       | Recharts Brush      | clean | 16.7 / 16.8 / 33.3        | 1            | 51             | 16.7 / 16.7 / 16.8        | 0            | 51             |
| phone, 4× CPU | ECharts slider      | clean | 16.7 / 33.4 / 50.0        | 19           | 17             | 16.7 / 33.4 / 33.4        | 16           | 16             |
| phone, 4× CPU | uPlot slider (ours) | clean | 16.7 / 33.3 / 33.4        | 7            | 39             | 16.7 / 33.4 / 33.4        | 12           | 35             |
| phone, 4× CPU | Recharts Brush      | clean | 16.7 / 66.7 / 100.0       | 26           | 9              | 16.7 / 66.6 / 66.7        | 22           | 8              |

Fairness notes:

- The uPlot window is a DOM box moved with CSSOM, and the overview chart is not redrawn while dragging; only the
  main chart redraws. ECharts repaints its whole canvas (chart and slider) on every change.
- The uPlot slider applies at most one window per animation frame (rAF coalescing, like the gesture code). ECharts
  runs with `throttle: 0`, so it applies every event.
- Plot heights are about equal: ECharts' grid is 260 px tall, uPlot's plot about 250 px (chart 288 px with axis,
  slider 44 px).
- Touch targets differ: the uPlot grips are 24 px wide hit areas, the slider 44 px tall. ECharts' handles are
  drawn icons on a 28 px slider; its move bar is 7 px.
- ECharts' `brushSelect` is turned off, so a drag on the window body moves it in both libraries (on, a drag on the
  data area starts a new brushed range).

**What the uPlot slider can't do that ECharts' slider does:** it shows no start/end labels while dragging
(`showDetail`), has no brush-a-new-range drag on the background (we turned that off in ECharts too, but it is
there), no separate move bar, no `zoomLock` or `realtime: false` options, and no animation. Neither slider is
keyboard operable or exposed to assistive technology.

**How much is ours:** `charts/uplot-ranger.ts` is 207 lines (179 without comments and blank lines) plus about
80 lines of CSS in `spike.css`. From uPlot's `zoom-ranger-grips` demo we kept the structure: a second uPlot over the
whole range, its select box as the window, grips placed inside the select box, and a window update that sets the
main chart's x scale. Our own: pointer events (mouse, touch, pen) with pointer capture instead of document mouse
listeners, grip hit areas mostly outside the edges, the narrow-window rule, a click outside the window moving it
there, clamping in time units, the shaded outside, the synchronous sync from the main chart, the time-in-range
strip and all styling. The demo's drag-to-brush on the overview is left out.

### Fancy style: cost against clean

Fancy turns on, per library: range-coloured line and fading area, smooth line, glow, a pulsing latest reading,
night shading and a "now" marker, a frosted tooltip with a trend, a fancier slider, and animated preset
transitions. ECharts uses its own animations for these (animation on, `animationDurationUpdate` 300 ms, tooltip
and axis-pointer transitions). uPlot and Recharts only animate the presets, with our 20-line rAF easing.
So fancy ECharts also animates during pan, zoom and slider drags, and the other two don't: the fancy rows are
not like for like.

| Profile       | Library  | Pan dropped clean → fancy | Pan updates/s | Zoom dropped clean → fancy | Zoom updates/s | Slider move dropped | Tooltip median (ms) | Tap INP median / max (ms) |
| ------------- | -------- | ------------------------- | ------------- | -------------------------- | -------------- | ------------------- | ------------------- | ------------------------- |
| desktop       | ECharts  | 0 → 0                     | 51 → 51       | 0 → 22                     | 18 → 18        | 0 → 7               | 15.3 → 16.1         | not measured              |
| desktop       | uPlot    | 0 → 0                     | 51 → 51       | 0 → 0                      | 18 → 18        | 0 → 0               | 14.3 → 14.3         | not measured              |
| desktop       | Recharts | 0 → 1                     | 51 → 28       | 0 → 19                     | 18 → 17        | 1 → 53              | 28.7 → 27.8         | not measured              |
| phone, 4× CPU | ECharts  | 26 → 60                   | 20 → 8        | 42 → 89                    | 14 → 4         | 19 → 70             | 43.4 → 90.5         | 56 / 72 → 168 / 416       |
| phone, 4× CPU | uPlot    | 0 → 30                    | 46 → 23       | 7 → 44                     | 35 → 11        | 7 → 44              | 24.9 → 41.7         | 32 / 32 → 56 / 56         |
| phone, 4× CPU | Recharts | 37 → 54                   | 11 → 7        | 34 → 63                    | 12 → 5         | 26 → 56             | 48.8 → 61.0         | 40 / 48 → 64 / 120        |

Recharts fancy had one 517 ms frame in every desktop slider-move run (p95 = max), probably the panorama chart re-rendering when the drag starts.
Phone frame times, fancy: ECharts pan p95 100 ms (zoom 183 ms), uPlot 50 ms (133 ms), Recharts 117 ms (233 ms).
All values with every run are in measurements.json (`<profile>/<library>/<style>`). The Recharts fancy rows come
from a rerun after a Brush panorama fix.

**Fancy is expensive everywhere on the throttled phone,** and no single item causes it. Indicative checks on the
phone profile (3 runs each, one item removed, before the last review fixes):

- ECharts: without its animations, pan dropped 51 frames and zoom 72 (with them about 74 and 107 in a 1-run
  baseline): the animations are about a third of the cost. Without the glow (shadowBlur), or with a still dot
  instead of the ripple, it was not clearly cheaper.
- uPlot: without the glow, the pulse animation or the spline, it was not clearly cheaper (30 to 38 dropped pan
  frames each). The cost is spread over the gradients, glow, spline and overlays, on a software-rendered canvas.
- Headless Chromium renders without a GPU here, so blur, shadows, `backdrop-filter` and CSS animations all cost
  CPU. On a real phone some of this moves to the GPU, so the fancy cost here is likely an upper bound.

### What the fancy style needed per library

Also shown on the page under the charts (`notes.ts`).

| Item                                                   | ECharts 6.1                                                                                                                  | uPlot 1.6                                                                                               | Recharts 3.11.3                                                                                                                             |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| Range-coloured line + fading area                      | partly built in: line by visualMap pieces; area is our pixel gradient (visualMap would paint low colours under all readings) | custom: canvas gradients with hard stops from resolved tokens (~25 lines)                               | built in: SVG linearGradient defs in user space via `useYAxisScale` (~40 lines JSX)                                                         |
| Smooth line                                            | built in (`smooth`)                                                                                                          | built in (`uPlot.paths.spline`)                                                                         | built in (`type="monotone"`)                                                                                                                |
| Glow                                                   | built in (`lineStyle.shadowBlur`)                                                                                            | custom: re-stroke the cached path with a canvas shadow (internal `_paths`)                              | built in (SVG filter)                                                                                                                       |
| Pulsing latest reading                                 | built in (`effectScatter` on its own `zlevel`)                                                                               | custom: DOM dot + CSS animation                                                                         | partly: `ReferenceDot` with our shape + CSS animation                                                                                       |
| Night shading + now marker                             | built in (markArea, markLine)                                                                                                | custom (draw hooks, ~20 lines)                                                                          | built in (ReferenceArea, ReferenceLine)                                                                                                     |
| Frosted tooltip (value, unit, trend, time, range pill) | partly: tooltip, confine and move animation built in; card is our HTML                                                       | custom: card div, positioned and clamped by our code                                                    | partly: content component (our card), built-in position and move animation                                                                  |
| Slider with time-in-range overview                     | partly: dataZoom styling; overview line only roughly range-coloured; no strip                                                | custom: our slider with range-coloured overview, time-in-range strip, glassy window, pill grips         | partly: Brush panorama (needs its own axis ids, else it overrides the main chart's x axis) and traveller shape; window fill fixed; no strip |
| Animations (first draw, preset transitions, tooltip)   | **built in**: animation on, 0 lines of easing code; off under reduced motion                                                 | custom: preset transitions only (shared `animateWindow`, ~20 lines); no first-draw or tooltip animation | partly: tooltip move built in; presets via the same ~20-line easing; first-draw animation off (restarts on every pan frame)                 |

To match ECharts' animations, uPlot and Recharts each needed the shared 20-line easing helper plus cancel-on-input
handling (about 10 lines each), and still have no first-draw animation and (uPlot) no tooltip animation.

### Where fancy breaks the data-graphics rules

Checked against `docs/process/review-frontend.md` (also listed on the page):

- Range colour on the line and area is colour-only encoding at 24 h / 14 d. Kept as mitigation: the band and
  dashed thresholds, shaped marks at ≤ 3 h, and a shape glyph plus text label in the tooltip.
- The time-in-range strip and the range-coloured overview are colour-only.
- The area reaches down to the axis minimum, so it is transparent below the target range; otherwise it shows low
  colours under in-range readings.
- Night shading has no label or legend.
- The frosted tooltip's text contrast depends on what is behind it (70 % surface + blur): not guaranteed 4.5:1.
- Glow and the fading area lower the line's contrast against the band.
- The trend arrow is shown by rotation only, so the word (rising, falling…) is shown next to it.
- Sliders are invisible to assistive technology (no role, no value text, no keyboard) in all three libraries.
- The fancy slider window and grips use primary at reduced alpha: 3:1 non-text contrast not checked.
- Motion: the ripple and the transitions are off under `prefers-reduced-motion` (read when the chart is built;
  production must listen for changes). The ripple is also off under forced colours. The canvas charts ignore
  forced colours entirely, in both styles.

Production notes: the tooltip card is built as an HTML string with every data field escaped. Production should
build it as DOM nodes with `textContent` (ECharts' formatter can return an element; uPlot can replace children).
A production slider should be a catalog component: keyboard operable, `role="slider"` with `aria-valuetext`,
tokens only.

### Screenshots

Each image shows ECharts, uPlot and Recharts side by side (left to right), made by `screenshots.mjs`: desktop at
24 h while hovering (light and dark), desktop at 3 h (shaped marks), and the Pixel 7 profile (light and dark).
"Before" is the first round (ECharts and uPlot only).

| View          | Before (first round)                                         | Clean                                                      | Fancy                                                      |
| ------------- | ------------------------------------------------------------ | ---------------------------------------------------------- | ---------------------------------------------------------- |
| Desktop light | [before-desktop-light](screenshots/before-desktop-light.png) | [clean-desktop-light](screenshots/clean-desktop-light.png) | [fancy-desktop-light](screenshots/fancy-desktop-light.png) |
| Desktop dark  | [before-desktop-dark](screenshots/before-desktop-dark.png)   | [clean-desktop-dark](screenshots/clean-desktop-dark.png)   | [fancy-desktop-dark](screenshots/fancy-desktop-dark.png)   |
| Desktop 3 h   | [before-desktop-3h](screenshots/before-desktop-3h.png)       | [clean-desktop-3h](screenshots/clean-desktop-3h.png)       | [fancy-desktop-3h](screenshots/fancy-desktop-3h.png)       |
| Phone light   | [before-phone-light](screenshots/before-phone-light.png)     | [clean-phone-light](screenshots/clean-phone-light.png)     | [fancy-phone-light](screenshots/fancy-phone-light.png)     |
| Phone dark    | [before-phone-dark](screenshots/before-phone-dark.png)       | [clean-phone-dark](screenshots/clean-phone-dark.png)       | [fancy-phone-dark](screenshots/fancy-phone-dark.png)       |

![Clean, desktop light](screenshots/clean-desktop-light.png)

![Fancy, desktop dark](screenshots/fancy-desktop-dark.png)

### Gesture checks and CSP

- Every run moved the visible window. Pan moved it by the same amount in all three libraries (15.2 h on desktop,
  17.3 to 17.6 h on the phone), so no input deltas were lost.
- The desktop wheel zoom ended at 49.9 h after 20 ticks in, in all three libraries and both styles.
- The page never scrolled or zoomed during a gesture.
- **CSP:** the page ran under the exact policy from `crates/t1scout/src/ui.rs` through every tab, both styles,
  themes and units, presets, pan buttons, gestures, slider drags and tooltips: 0 violations, 0 "Refused to …"
  messages, 0 failed requests. The only console error is the browser's own `/favicon.ico` 404. The tooltip cards
  use classes only; inline `style=""` from HTML would be blocked.

**Added gzip** (each library's lazy chunk plus what it pulls in, gzip -9; both styles included): ECharts 192.8 KB,
Recharts 125.5 KB, uPlot 27.5 KB. The page's own React, Tailwind and font chunk is shared and not counted.

## Method (measured)

- **Build and serving:** `pnpm spike:interaction:build`, then served by a small static server in `measure.mjs`. It sends the Content-Security-Policy header parsed from `ui.rs`.
- **Browser:** Playwright 1.66.1, Chromium in the new headless mode, on one x86-64 Linux desktop machine, with software rendering (no GPU).
- **Desktop profile:** 1280×900 viewport, DPR 1, no throttling.
- **Phone profile:** Playwright's `Pixel 7` device (412×915, DPR 2.625, touch, mobile), plus CDP `Emulation.setCPUThrottlingRate` 4.
- **Fresh page per run:** each run gets a new context and page. An unrecorded warm-up gesture runs first (a short drag, then two wheel ticks or a small pinch), and the view is then reset to 24 h. Only single-library tabs are measured.
- **Input:** raw CDP `Input.dispatchMouseEvent` / `Input.dispatchTouchEvent`, sent on a fixed wall-clock schedule without waiting for each event to be handled.
  - The script records how far the last send ended up behind its slot.
  - Desktop: at most 16 ms (pan) and 53 ms (zoom).
  - Phone: ECharts up to 97 ms, Recharts up to 58 ms, uPlot up to 32 ms. CDP serialises events while the main thread is busy, so the slower libraries received their input somewhat later than scheduled.
- **Pan:** from the latest 24 h, drag from 20 % to 80 % of the chart width in 60 moves, 16.7 ms apart (1 s). Mouse on desktop, one finger on the phone.
- **Zoom:**
  - Desktop: from the 14 d view, 20 wheel ticks in (deltaY −120, 50 ms apart) at the centre, then 20 out.
  - Phone: from 14 d, a two-finger pinch from 40 px to 300 px apart in 60 moves over 1 s.
- **Frames:**
  - An in-page `requestAnimationFrame` loop records frame timestamps during the gesture plus 150 ms.
  - "Dropped" counts missed vsyncs: a 50 ms interval counts as 2.
  - "Window updates/s" is the number of distinct visible windows the chart reported per second. A chart that renders frames but shows a stale window can't look smooth this way.
  - Long animation frames come from a `long-animation-frame` PerformanceObserver, filtered by start time.
- **Slider drag:** from a 3-day window (the 3 d preset) at the end of the data, the window body or its left grip is dragged 15 % of the slider width to the left in 60 moves over 1 s. Window and grip positions come from the DOM for uPlot (`.u-select`) and Recharts (`.recharts-brush-slide`, `-traveller`), and are computed from the configured geometry for ECharts (canvas).
- **Styles:** every scenario runs for both styles (`?style=clean|fancy`). Fancy waits for ECharts' first-draw animation (700 ms) and preset transitions before recording. `LIBS`, `STYLES` and `PROFILES` environment variables filter a run; two blocks were rerun that way (see the notes above).
- **Tooltip latency:**
  - Desktop: 2 × 20 hovers at different x positions, moving off the chart in between.
  - Phone: 2 × 10 taps, tapping outside the chart in between.
  - Latency runs from the input event's `timeStamp` (pointerdown, pointermove or pointerup, whichever comes first) to the first DOM change of the tooltip (MutationObserver on subtree, attributes and text), plus the next animation frame.
  - Phone taps also record Event Timing (`event` entries with an `interactionId`, 16 ms threshold). That gives "Tap INP", the input-to-next-paint time of the slowest event of each tap. All 20 taps per library were over 16 ms, so none are missing.

## Not measured

- Real devices. Headless Chromium uses software rendering and runs rAF at 60 Hz. CPU throttling is a stand-in for a phone, not a phone. Real GPUs favour canvas (ECharts, uPlot) more than this setup does.
- Safari / iOS and Firefox.
- Trackpad pinch and smooth-scroll wheel on desktop, and momentum or fling on touch.
- Desktop under CPU throttling. At full desktop speed all three hold 60 fps, so the desktop rows only show tooltip latency and size differences.
- Memory use, and frame times of the "All side by side" tab.
- Each fancy item on its own: only the indicative 3-run checks above, on the phone profile.
- The slider's background click (move the window there) and the narrow-window rule were tried by hand, not measured.
- Keyboard and screen-reader behaviour. These were checked by reading the libraries' docs and the rendered DOM, not with a screen reader or measurements (see below).

## What each library could and couldn't do

The same lists are shown on the page under each chart (`notes.ts`).

|                                  | ECharts 6.1                                               | uPlot 1.6                                                            | Recharts 3.11.3                                                  |
| -------------------------------- | --------------------------------------------------------- | -------------------------------------------------------------------- | ---------------------------------------------------------------- |
| Wheel zoom                       | built in (dataZoom inside)                                | custom (`gestures.ts`)                                               | custom (`gestures.ts`)                                           |
| Drag pan                         | built in                                                  | custom                                                               | custom                                                           |
| Pinch zoom / one-finger pan      | built in                                                  | custom                                                               | custom                                                           |
| Range slider / overview          | built in (slider with data shadow)                        | custom (`uplot-ranger.ts`, from uPlot's zoom-ranger-grips demo)      | Brush (built in, index range; panorama in the fancy style)       |
| Hover / tap tooltip              | built in; text only under the CSP; tap tooltip stays open | tooltip data built in, box custom; tap through emulated mouse events | built in (custom content component)                              |
| Presets 3 h / 24 h / 14 d, reset | `dispatchAction('dataZoom')`                              | `setScale`                                                           | React state                                                      |
| Shaped marks at ≤ 3 h            | custom switch on `datazoom` (series swap)                 | custom canvas draw hook                                              | built in (Scatter `shape`), switch in render                     |
| Target band, threshold lines     | built in (markArea, markLine)                             | custom draw hooks                                                    | built in (ReferenceArea, ReferenceLine)                          |
| Light/dark                       | colours resolved from tokens, chart rebuilt               | colours resolved, chart rebuilt                                      | CSS variables directly                                           |
| Downsampling                     | LTTB built in                                             | not needed (draws all 4032 points fast)                              | none: all points as SVG                                          |
| Keyboard                         | none on the chart                                         | none                                                                 | arrow keys move the tooltip (`accessibilityLayer`)               |
| Screen reader                    | generated description (aria component)                    | nothing (bare canvas)                                                | focusable chart (`accessibilityLayer`), no generated description |
| Keyboard zoom/pan                | page buttons only (Earlier / Later / presets)             | same                                                                 | same                                                             |

The Recharts Brush with controlled indices copies them into Recharts' internal store in an effect. Each gesture
frame is therefore two renders, which is part of the Recharts cost above.

## Recommendation

**uPlot** for the interactive glucose chart.

- **Smoothness:** it is the only candidate that stays at 60 fps during pan and pinch on the throttled phone profile (0 dropped frames in pan, 7 in pinch with the new gradient fill, 1 without it). It also has the fastest tooltip: 14 ms on desktop, 25 ms on the phone.
- **Slider:** an ECharts-style range slider was about 180 lines on top of uPlot's own demo, and on the phone it dropped fewer frames than ECharts' built-in slider (7 and 12 against 19 and 16) with twice the window updates per second.
- **Looks:** with a gradient fill, a subtle grid, a card tooltip and the slider, the clean uPlot chart looks on a par with ECharts (screenshots above). The fancy extras are possible but cost a lot of phone frame time in every library; keep them out of the interactive chart, or limit them to things like the shaded night hours.
- **Size:** 27.5 KB gzip including the slider and styles, against 125.5 KB for Recharts and 192.8 KB for ECharts.
- **Custom code:** the interactions it lacks are small and now prototyped. The gesture code is about 120 lines, the range slider about 180 lines plus 80 lines of CSS, plus a tooltip div and canvas draw hooks for the band, lines and shaped marks.
- **Cost:** everything around the plot is ours: axes, tooltip box, accessibility. The canvas exposes nothing to assistive technology, so the accessible layer (a text summary or table, keyboard-reachable range controls) has to be built anyway. That is true for ECharts' canvas too, whose generated description is generic.

**ECharts is the fallback.** Choose it if built-ins matter more than weight and phone smoothness. It does every interaction out of the box, including the overview slider and LTTB, with no CSP problems once tooltips are text only. Its animations are built in with no code of ours. But it adds 193 KB gzip and ran at about 30 fps (33 ms frames) during pan and pinch on the 4× throttled phone.

**Recharts is not recommended for an interactive chart today.**

- 3.11.3 has no zoom or pan. With custom gestures, every frame is a React re-render of the SVG, which produced 11 to 12 long frames per one-second gesture on the phone (p95 50 to 83 ms, up to 133 ms).
- Its tooltip is one frame slower than the others on desktop (28 ms).
- Worth re-testing once `ZoomAndPan` ships in a release. The render cost per frame is unlikely to change much, because the chart is still SVG re-rendered through React.
