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
16.7 ms means 60 fps.

| Profile       | Library  | Pan frame p50 / p95 / max (ms) | Pan dropped frames | Pan window updates/s | Zoom frame p50 / p95 / max (ms) | Zoom dropped frames | Zoom window updates/s | Tooltip latency median / p95 (ms) | Tap INP median / max (ms) | Added gzip (KB) |
| ------------- | -------- | ------------------------------ | ------------------ | -------------------- | ------------------------------- | ------------------- | --------------------- | --------------------------------- | ------------------------- | --------------- |
| desktop       | ECharts  | 16.7 / 16.8 / 16.8             | 0                  | 51                   | 16.7 / 16.8 / 16.8              | 0                   | 18                    | 14.8 / 15.9                       | not measured              | 182.4           |
| desktop       | uPlot    | 16.7 / 16.8 / 16.8             | 0                  | 51                   | 16.7 / 16.7 / 16.8              | 0                   | 18                    | 14.0 / 14.5                       | not measured              | 24.4            |
| desktop       | Recharts | 16.7 / 16.8 / 16.8             | 0                  | 51                   | 16.7 / 16.8 / 16.8              | 0                   | 18                    | 28.3 / 29.7                       | not measured              | 119.5           |
| phone, 4× CPU | ECharts  | 33.2 / 50.0 / 50.1             | 29                 | 20                   | 33.3 / 66.6 / 66.7              | 36                  | 17                    | 43.4 / 55.5 ¹                     | 56 / 72                   | 182.4           |
| phone, 4× CPU | uPlot    | 16.7 / 16.7 / 16.8             | 0                  | 50                   | 16.7 / 16.8 / 33.4              | 2                   | 38                    | 24.3 / 25.8                       | 32 / 32                   | 24.4            |
| phone, 4× CPU | Recharts | 16.7 / 50.0 / 66.7             | 26                 | 15                   | 16.7 / 83.4 / 133.2             | 33                  | 12                    | 49.1 / 50.5                       | 40 / 48                   | 119.5           |

Long animation frames (over 50 ms) during the 1 s gesture on the phone profile:

- Recharts: 12 frames (746 ms in total) during pan, 11 frames (836 ms) during pinch.
- ECharts: 1 frame (58 ms) during pinch.
- uPlot: none.

On desktop, no library had any.

**Gesture checks.** These make sure no run looked smooth because it did nothing:

- Every run moved the visible window.
- Pan moved the window by the same amount in all three libraries, within 3 %. That is 15.2 to 15.3 h on desktop and 17.3 to 17.8 h on the phone, so no input deltas were lost.
- The desktop wheel zoom ended at the same span in all three libraries (49.9 h after 20 ticks in). ECharts and the custom code both zoom 1.1× per wheel event.
- On the phone, the same pinch gave 31.0 h in ECharts and 44.8 h in uPlot and Recharts. ECharts' built-in pinch zooms harder than the shared gesture code.
- The page never scrolled or zoomed during a gesture.

¹ ECharts keeps its tooltip open after a tap outside the chart, so on the phone this measures moving the open
tooltip to a new point, not opening it. The other two libraries had a hidden tooltip before 38 of 40 samples.

**CSP.** The page ran under the exact policy from `crates/t1scout/src/ui.rs`, through every tab, both themes,
both units, the presets, pan buttons, gestures and tooltips:

- 0 `securitypolicyviolation` events, 0 "Refused to …" console messages, 0 failed requests.
- The only console error is a 404 for `/favicon.ico`. The browser requests it on its own, and the spike page has none.
- ECharts' tooltip formatter returns text plus `<br>`. Its default coloured markers would add inline `style=""` through innerHTML, which this policy blocks.

**Added gzip.** Each library's lazy chunk plus what it pulls in, compressed with gzip -9:

| Library  | What's counted                                                                                   | Added gzip |
| -------- | ------------------------------------------------------------------------------------------------ | ---------- |
| ECharts  | line, scatter, grid, markArea/markLine, tooltip, dataZoom inside + slider, aria, canvas renderer | 182.4 KB   |
| Recharts | Recharts plus the shared gesture code                                                            | 119.5 KB   |
| uPlot    | uPlot JS + CSS plus the shared gesture code                                                      | 24.4 KB    |

The page's own React, Tailwind and font chunk is shared and not counted.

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
- Keyboard and screen-reader behaviour. These were checked by reading the libraries' docs and the rendered DOM, not with a screen reader or measurements (see below).

## What each library could and couldn't do

The same lists are shown on the page under each chart (`notes.ts`).

|                                  | ECharts 6.1                                               | uPlot 1.6                                                            | Recharts 3.11.3                                                  |
| -------------------------------- | --------------------------------------------------------- | -------------------------------------------------------------------- | ---------------------------------------------------------------- |
| Wheel zoom                       | built in (dataZoom inside)                                | custom (`gestures.ts`)                                               | custom (`gestures.ts`)                                           |
| Drag pan                         | built in                                                  | custom                                                               | custom                                                           |
| Pinch zoom / one-finger pan      | built in                                                  | custom                                                               | custom                                                           |
| Range slider / overview          | built in (slider with data shadow)                        | not available                                                        | Brush (built in, index range, no mini chart here)                |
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

- **Smoothness:** it is the only candidate that stays at 60 fps during pan and pinch on the throttled phone profile (0 and 2 dropped frames, about 50 window updates/s, no long frames). It also has the fastest tooltip: 14 ms on desktop, 24 ms on the phone.
- **Size:** 24 KB gzip, against 119 KB for Recharts and 182 KB for ECharts.
- **Custom code:** the interactions it lacks are small and now prototyped. The gesture code is about 120 lines, plus a tooltip div and canvas draw hooks for the band, lines and shaped marks.
- **Cost:** everything around the plot is ours: axes, tooltip box, accessibility. The canvas exposes nothing to assistive technology, so the accessible layer (a text summary or table, keyboard-reachable range controls) has to be built anyway. That is true for ECharts' canvas too, whose generated description is generic.

**ECharts is the fallback.** Choose it if built-ins matter more than weight and phone smoothness. It does every interaction out of the box, including the overview slider and LTTB, with no CSP problems once tooltips are text only. But it adds 182 KB gzip and ran at about 30 fps (33 ms frames) during pan and pinch on the 4× throttled phone.

**Recharts is not recommended for an interactive chart today.**

- 3.11.3 has no zoom or pan. With custom gestures, every frame is a React re-render of the SVG, which produced 11 to 12 long frames per one-second gesture on the phone (p95 50 to 83 ms, up to 133 ms).
- Its tooltip is one frame slower than the others on desktop (28 ms).
- Worth re-testing once `ZoomAndPan` ships in a release. The render cost per frame is unlikely to change much, because the chart is still SVG re-rendered through React.
