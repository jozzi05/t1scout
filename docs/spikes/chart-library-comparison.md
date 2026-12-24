# Chart library comparison for the glucose chart

Spike for #302. Follows the review of the hand-built SVG chart on #296. The chart component itself stays #192.
Checked and measured on 2026-12-22.

Updated 2026-12-24: the first round did not test interaction, so a follow-up spike measured zoom, pan, pinch,
tooltips and range sliders ([Interactivity follow-up](#interactivity-follow-up)). The maintainer chose
**uPlot** ([Decision](#decision-uplot-maintainer-2026-12-24)), after first picking Apache ECharts. The
first-round comparison and recommendation below are kept unchanged as history.

## Goal

Pick an open-source charting library for the glucose chart instead of a hand-built SVG chart. The comparison
should let the maintainer decide from the screenshots and the numbers. The chart shows readings over time, the
target range band and the low/high threshold lines. It needs a 3 h, 24 h and 14-day view, light and dark themes,
and mg/dL and mmol/L.

The final chart still has to follow [the data graphics rules](../process/review-frontend.md) whatever the
library. The chart is `aria-hidden` and backed by our own text summary and data table. Marks are told apart by
shape and colour. Colours come from the theme tokens. So for us a library's built-in accessibility matters less
than these three things:

- whether it can be hidden cleanly;
- whether it can draw shaped marks;
- whether it takes our tokens.

## Method

All prototypes were throwaway code in `web/spike/` and are not committed. The screenshots are kept on the
separate branch `screenshots/pr-302` and linked from this doc.

- **Same chart, same data.** Each library gets the same `ChartInput`: 960 × 360 px, a fixed y domain of
  40–350 mg/dL, y ticks at the four thresholds and fixed time ticks. The data is a seeded synthetic curve
  (`web/spike/data.ts`, mulberry32, seed 302) with a daily wave, meals, a night dip and noise. It is generated
  only, never real data. Thresholds are `DEFAULT_THRESHOLDS` from `web/src/glucose/format.ts` and unit
  conversion is `toDisplay()`, so mmol/L uses the app's own rounding. The 3 h view draws shaped marks:
  ▼ below target, ● in range and ▲ above target, coloured with the glucose range tokens. The 24 h and 14 d views
  draw a line.
- **Theme tokens.** SVG renderers get `var(--color-…)` strings straight from `web/src/styles.css`. Canvas
  renderers can't read CSS variables, so they get colours resolved inside the themed page: computed style →
  1×1 canvas → `rgba()`. This is done because Chart.js and ECharts parse colour strings themselves. We did not
  test whether they accept raw `oklch()`. The target band is `color-mix()` of `glucose-in-range` at 18 %. The
  threshold lines use `glucose-low` and `glucose-high`, dashed.
- **Bundle size (measured).** `web/spike/build-all.sh` runs one `vite build` per library (`SPIKE_LIB=<lib>`)
  of the same page and sums `gzip -9` of the emitted JS and CSS. The baseline is the same page with no chart
  library (React, styles, data generator): **75.9 kB**. "Added" is a library build minus that baseline. Only
  the modules the prototype imports are counted (ECharts via `echarts/core` + `LineChart`, `ScatterChart`, grid,
  mark area and mark line, plus the canvas renderer; Chart.js with only the controllers and elements it uses).
- **CSP (measured).** `web/spike/run.mjs` serves each build with the exact `Content-Security-Policy` from
  `crates/t1scout/src/ui.rs`. It records every `securitypolicyviolation` event and console error in headless
  Chromium (Playwright 1.66.1) across all 9 renders per library. The built JS is also searched for `eval(`
  and `new Function`.
- **Render time (measured).** `run.mjs` loads each page 7 times per view and reports the median. The timer
  runs from `createRoot().render()` to the last DOM mutation inside the chart. Canvas libraries draw
  synchronously in the same task, so their drawing is included. There is no animation. Measured on a desktop
  CPU with headless Chromium. Baseline without a library: 8 ms. These are **first-render
  times on a desktop CPU**. Phones will be several times slower. Hover, tooltip and zoom smoothness was
  **not measured**.
- **DOM and ARIA (measured).** `web/spike/dom.mjs` counts the elements, focusable elements and ARIA
  attributes inside the rendered chart.
- **Repository health.** From the GitHub API (`gh api repos/<repo>`, `/commits`, `/releases`, and search for
  open issues and PRs separately) and the npm registry (`npm view`, npm downloads API) on 2026-12-22. The
  "maintainers" column is the npm publisher count plus our reading of who drives the repository.
  GitHub's contributor statistics were still being computed for some repositories, so active-contributor
  counts are **not reported**.

Commands, from `web/` in the prototype worktree:

```bash
spike/build-all.sh                    # one vite build per library, prints raw and gzip size
node spike/run.mjs <screens-dir>      # CSP check, 9 screenshots and 24 h / 14 d timings per library
node spike/dom.mjs                    # DOM size, focusable elements and ARIA per library
```

## Comparison

"Added gzip" is measured against the 75.9 kB baseline. "14 d render" is the median of 7 runs with 4032 readings
(the 24 h view, 288 readings, is in each section). Health data is from 2026-12-22.

| Library | Licence | Repository health | React 19 + TS | Theme tokens | Strict CSP (measured) | Added gzip (measured) | 14 d render (measured) | Accessibility for our rules | Community |
|---|---|---|---|---|---|---|---|---|---|
| **Recharts** 3.11.3 | MIT | Commit today; 12 stable releases in 12 months, last 2026-11-29; 416 open issues; 3 npm publishers, active core team | Peer `react ^19`; own types | `var(--color-*)` directly (SVG) | Pass: no violations, no `eval` | +111.9 kB | 130 ms | SVG, `aria-hidden` works; **default `accessibilityLayer` adds a focusable `role="application"`, must be turned off**; shapes via `shape` prop | Most-used React chart lib (≈72 M weekly downloads); the usual default in React guides |
| **visx** 4.0.0 | MIT | Last commit and release 2026-06; v4 after 19 months without a release; 118 open issues; Airbnb repo, 3 publishers | Peer `react ^19`; own types | `var(--color-*)` directly (SVG) | Pass | +23.9 kB | 30 ms | Nothing built in: full control; SVG; no focusables | Low-level D3 primitives for React; recommended when you need control |
| **Apache ECharts** 6.1.0 | Apache-2.0 | Commit 2026-12-15; release 2026-05; about one major or minor a year; 1215 open issues; Apache project, 9 publishers | No React wrapper used (imperative, 20 lines); own types | Resolved colours only (canvas); re-render on theme change; no `forced-colors` | Pass | +164.7 kB | 59 ms | Canvas; opt-in `aria` component generates a description and decal patterns | Recommended for large data sets; huge user base |
| **uPlot** 1.6.32 | MIT | Commit today; last release 2025-03 (21 months); 54 open issues; **one maintainer** | No React wrapper (imperative); own types | Resolved colours only (canvas) | Pass | +22.6 kB | 18 ms | Canvas; no accessibility features; we draw shapes in a hook | Niche, performance-first time-series library |
| **Chart.js** 4.6.3 + react-chartjs-2 6.0.2 + annotation 3.1.0 | MIT | Commit yesterday; 4 releases since 2026-10; 423 open issues; 5 publishers | Wrapper peer `react ^19`; own types | Resolved colours only (canvas) | Pass | +63.9 kB | 59 ms | Canvas with `role="img"`; docs ask for a fallback | Very widely used; generic |
| **Nivo** 0.99.0 | MIT | Last commit 2026-07; last release 2025-05 (19 months); 44 open issues; **one maintainer** | Peer `react ^19`; own types | `var(--color-*)` directly (SVG) | Pass | +93.6 kB | 50 ms | SVG with `role="img"`; shapes via `pointSymbol` | Popular for good-looking defaults |
| **Observable Plot** 0.6.19 | ISC | Commit 2026-12-12; release 2026-11; 256 open issues; Observable team, 4 publishers | No React wrapper (returns an SVG node); own types | `var(--color-*)` directly with `color: {type: 'identity'}` | **Fail: injects an inline `<style>` element on every render** (`style-src-elem`) | +89.7 kB | 24 ms | SVG; labels its own axes with `aria-label`; `ariaLabel`/`ariaDescription` options | Strong for exploratory and static charts |

No library uses `eval` or `new Function` (measured: none in any bundle and no `script-src` violation).
Setting styles through the CSSOM (`el.style.x = …`, React `style` props) is allowed under `style-src 'self'`.
Only `<style>` elements and `style` attributes from HTML or `setAttribute` are blocked, and only Plot does that.

## Libraries

### Recharts

Declarative React components (`ComposedChart`, `XAxis`, `ReferenceArea`, `ReferenceLine`, `Line`, `Scatter`)
that map one-to-one onto our chart. The prototype is 30 lines.

- **Pros:** reads like our catalog components (JSX, typed props). The band and thresholds are first-class
  components. SVG output takes `var(--color-*)` directly, so light/dark and `forced-colors` follow the CSS
  with no JavaScript. Custom marks via `shape` keep the shape encoding. Very actively maintained (12 releases
  in 12 months, commits daily). It is the community default, so answers and examples are easy to find.
- **Cons:** the largest of the SVG options (+111.9 kB gzip; Recharts 3 brings Redux Toolkit and Immer). The
  chart should be lazy-loaded with its page. It is the slowest first render here (130 ms at 14 d, 97 ms at
  24 h; measured). That is fine on a desktop but should be checked on a phone. Each reading is a React element
  in 3 h mark mode. The 14 d line is a single path (102 elements). The default `accessibilityLayer` puts a
  focusable `role="application"` element inside the chart (measured). Inside our `aria-hidden` chart that is an
  axe `aria-hidden-focus` violation, so we set `accessibilityLayer={false}`. Our own data table replaces it.
- **Accessibility:** keyboard moves a tooltip between points (accessibility layer, off for us). No data table
  or text alternative is built in; ours are required anyway. Shape plus colour marks are shown in the 3 h
  screenshots.
- **CSP:** passes (measured).
- **Bundle size:** +111.9 kB gzip (measured).
- **Performance:** 24 h 97 ms, 14 d 130 ms (median of 7; measured).

#### Screenshots

![Recharts 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-24h-light-mgdl.png)
![Recharts 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-24h-dark-mmol.png)
![Recharts 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/recharts-14d-light-mgdl.png)

### visx

Airbnb's React bindings for D3 scales, axes, shapes and glyphs. We write the SVG. visx gives correct scales,
ticks and axes.

- **Pros:** smallest SVG option (+23.9 kB gzip) and fast (30 ms at 14 d). Packages are split
  (`@visx/scale`, `@visx/axis`, `@visx/shape`, …), so only what is used is installed. The output is plain SVG
  that we control completely, so the review standard (geometry from SVG attributes, non-scaling strokes, sizes
  of marks) is easy to meet. Tokens work directly.
- **Cons:** it is a toolkit, not a chart. The band, threshold lines, marks, tooltips and legends are our code,
  which is the closest of all options to the hand-built chart that was rejected. The defaults show this:
  without our own label offsets the axis labels overlap the axis (seen while building the prototype). Release
  cadence is slow: v4.0.0 in 2026-06 after 19 months, and no commits since.
- **Accessibility:** none built in (measured: no roles, no focusables). Everything is ours, which fits our
  rules but costs work.
- **CSP:** passes (measured).
- **Bundle size:** +23.9 kB gzip (measured).
- **Performance:** 24 h 27 ms, 14 d 30 ms (measured).

#### Screenshots

![visx 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-24h-light-mgdl.png)
![visx 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-24h-dark-mmol.png)
![visx 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/visx-14d-light-mgdl.png)

### Apache ECharts

A full charting engine (zrender) with canvas or SVG renderers, configured with one option object.

- **Pros:** the richest feature set: data zoom, brushing, LTTB down-sampling for very long series, built-in
  `markArea`/`markLine`, and an opt-in `aria` component that writes a generated description and can add decal
  patterns. Polished defaults. Fast on canvas (59 ms at 14 d). An Apache project with many contributors.
- **Cons:** the largest bundle even when tree-shaken (+164.7 kB gzip). It is one large option object (typed, but
  callbacks get loosely typed parameters), not React components. We wrap it in an effect. With the canvas renderer it can't read our CSS
  variables: colours must be resolved in JavaScript and the chart redrawn when the theme changes, and canvas
  pixels are not adapted by `forced-colors`. The SVG renderer was not tried. 1215 open issues.
- **Accessibility:** canvas, so no text is in the DOM. The `aria` component gives a generated description
  ([handbook](https://echarts.apache.org/handbook/en/best-practices/aria)). We hide the chart and use our own
  table.
- **CSP:** passes (measured).
- **Bundle size:** +164.7 kB gzip (measured).
- **Performance:** 24 h 51 ms, 14 d 59 ms (measured).

#### Screenshots

![ECharts 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-24h-light-mgdl.png)
![ECharts 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-24h-dark-mmol.png)
![ECharts 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/echarts-14d-light-mgdl.png)

### uPlot

A tiny, very fast canvas time-series plotter.

- **Pros:** the smallest (+22.6 kB gzip, including its CSS) and the fastest here (18 ms at 14 d; measured).
  It is built for exactly this shape of data (dense time series) and stays fast far beyond 14 days.
- **Cons:** imperative API with canvas draw hooks. The band, threshold lines and shaped marks are all our own
  canvas code in the prototype, which is hand-drawing again, only on canvas. It has the same canvas limits as
  ECharts (resolved colours, redraw on theme change, no `forced-colors`). There is **one maintainer** and no
  release in 21 months (last 1.6.32, 2025-03), although commits continue.
- **Accessibility:** none built in (measured: no roles). Its HTML legend can show values, but we hide it.
- **CSP:** passes (measured). It sets sizes through the CSSOM, which is allowed.
- **Bundle size:** +22.6 kB gzip (measured).
- **Performance:** 24 h 17 ms, 14 d 18 ms (measured).

#### Screenshots

![uPlot 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-24h-light-mgdl.png)
![uPlot 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-24h-dark-mmol.png)
![uPlot 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/uplot-14d-light-mgdl.png)

### Chart.js (react-chartjs-2, chartjs-plugin-annotation)

The best-known general canvas chart library, used through the React wrapper. The band and thresholds come from
the annotation plugin.

- **Pros:** mature and very widely used, with active releases (4 since 2026-10). Scriptable options give the
  shape encoding per point (`pointStyle`, `pointRotation`). Mid-size bundle (+63.9 kB gzip for all three
  packages).
- **Cons:** canvas, with the same token and `forced-colors` limits as ECharts and uPlot. The annotation plugin
  is a separate project with 3 recent contributors and no release since 2024-10. The wrapper needs a sized
  parent element. The prototype used a `style` prop; the real component would use a class, because our lint
  bans inline `style`.
- **Accessibility:** canvas with `role="img"` (measured). The docs ask for an `aria-label` and fallback content
  ([accessibility](https://www.chartjs.org/docs/latest/general/accessibility.html)). We hide it and use our own
  table.
- **CSP:** passes (measured).
- **Bundle size:** +63.9 kB gzip (measured).
- **Performance:** 24 h 42 ms, 14 d 59 ms (measured).

#### Screenshots

![Chart.js 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-24h-light-mgdl.png)
![Chart.js 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-24h-dark-mmol.png)
![Chart.js 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/chartjs-14d-light-mgdl.png)

### Nivo

React chart components on D3 with a theme object, rendering SVG (canvas variants exist for some charts).

- **Pros:** SVG with tokens used directly, good-looking defaults, and `markers` for the threshold lines. Custom
  layers (we used one for the band) and `pointSymbol` for shaped marks.
- **Cons:** essentially **one maintainer**. No release in 19 months (0.99.0, 2025-05) and no commits since
  2026-07. Still pre-1.0. +93.6 kB gzip. The theme object duplicates our tokens in JavaScript (axis, grid and
  text colours).
- **Accessibility:** SVG with `role="img"` (measured) and `ariaLabel` props. No table built in.
- **CSP:** passes (measured).
- **Bundle size:** +93.6 kB gzip (measured).
- **Performance:** 24 h 35 ms, 14 d 50 ms (measured).

#### Screenshots

![Nivo 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-24h-light-mgdl.png)
![Nivo 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-24h-dark-mmol.png)
![Nivo 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/nivo-14d-light-mgdl.png)

### Observable Plot

A concise grammar-of-graphics API from the D3 team that returns an SVG element.

- **Pros:** the shortest prototype code and fast (24 ms at 14 d). It has `symbol` and `rotate` channels for
  shape encoding, `ariaLabel` and `ariaDescription` options, and it labels its own axes.
- **Cons:** **it fails our CSP.** Every render inserts an inline `<style>` element, and `style-src 'self'`
  blocks it (measured: a `style-src-elem` violation and a console error on each page). The chart still draws,
  but our CSP smoke test treats any violation as a failure. Avoiding it would need a patch, or loosening the
  CSP, which the project does not do. It is not React. Per-mark colours need `color: { type: 'identity' }`,
  otherwise token strings are taken as categories. It also round-trips through the DOM by hand in an effect.
- **Accessibility:** SVG with `aria-label` on its axis groups (measured). No table built in.
- **CSP:** **fails** (measured).
- **Bundle size:** +89.7 kB gzip (measured).
- **Performance:** 24 h 21 ms, 14 d 24 ms (measured).

#### Screenshots

These were taken under the CSP, so the injected style was blocked. This is how it would look in t1scout.

![Plot 24 h, light, mg/dL](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-24h-light-mgdl.png)
![Plot 24 h, dark, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-24h-dark-mmol.png)
![Plot 3 h, light, mmol/L](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-3h-light-mmol.png)

All renders:
[3h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-3h-light-mgdl.png) ·
[3h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-3h-light-mmol.png) ·
[3h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-3h-dark-mgdl.png) ·
[3h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-3h-dark-mmol.png) ·
[24h-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-24h-light-mgdl.png) ·
[24h-light-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-24h-light-mmol.png) ·
[24h-dark-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-24h-dark-mgdl.png) ·
[24h-dark-mmol](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-24h-dark-mmol.png) ·
[14d-light-mgdl](https://raw.githubusercontent.com/jozzi05/t1scout/screenshots/pr-302/plot-14d-light-mgdl.png)

### Not prototyped

- **Victory** (used by Tidepool, see below) and **Plotly** (Tidepool's blip): not built because of the time box.
  Plotly's basic distribution is a large prebuilt bundle and is not tree-shakeable as ES modules. This was
  **not measured**. Victory would be the next candidate if neither recommendation is accepted.
- **Commercial or open-core libraries** (Highcharts, AG Charts, amCharts): out of scope, since the issue asks
  for open source.

## Repository health sources

Checked 2026-12-22 with `gh api` (repository, latest commit, releases, open issue and PR search) and
`npm view` / `api.npmjs.org/downloads`:

| Library | Repository | npm | Last commit | Last release | Releases in last 12 months (npm, stable) | Open issues / PRs | npm publishers | Weekly downloads |
|---|---|---|---|---|---|---|---|---|
| Recharts | [recharts/recharts](https://github.com/recharts/recharts) | [recharts](https://www.npmjs.com/package/recharts) | 2026-12-22 | 3.11.3, 2026-11-29 | 12 | 416 / 133 | 3 | 71.6 M |
| visx | [airbnb/visx](https://github.com/airbnb/visx) | [@visx/shape](https://www.npmjs.com/package/@visx/shape) | 2026-06-22 | 4.0.0, 2026-06-11 | 1 | 118 / 59 | 3 | 13.2 M |
| ECharts | [apache/echarts](https://github.com/apache/echarts) | [echarts](https://www.npmjs.com/package/echarts) | 2026-12-15 | 6.1.0, 2026-05-19 | 1 | 1215 / 340 | 9 | 12.7 M |
| uPlot | [leeoniya/uPlot](https://github.com/leeoniya/uPlot) | [uplot](https://www.npmjs.com/package/uplot) | 2026-12-22 | 1.6.32, 2025-03-14 | 0 | 54 / 14 | 1 | 1.3 M |
| Chart.js | [chartjs/Chart.js](https://github.com/chartjs/Chart.js) | [chart.js](https://www.npmjs.com/package/chart.js) | 2026-12-21 | 4.6.3, 2026-12-06 | 3 | 423 / 103 | 5 | 19.2 M |
| react-chartjs-2 | [reactchartjs/react-chartjs-2](https://github.com/reactchartjs/react-chartjs-2) | [react-chartjs-2](https://www.npmjs.com/package/react-chartjs-2) | 2026-12-19 | 6.0.2, 2026-12-19 | 3 | 1 / 4 | 4 | 6.6 M |
| chartjs-plugin-annotation | [chartjs/chartjs-plugin-annotation](https://github.com/chartjs/chartjs-plugin-annotation) | [chartjs-plugin-annotation](https://www.npmjs.com/package/chartjs-plugin-annotation) | 2026-11-19 | 3.1.0, 2024-10-16 | n/a | 28 / 31 | n/a | n/a |
| Nivo | [plouc/nivo](https://github.com/plouc/nivo) | [@nivo/line](https://www.npmjs.com/package/@nivo/line) | 2026-07-21 | 0.99.0, 2025-05-23 | 0 | 44 / 39 | 1 | 1.3 M |
| Observable Plot | [observablehq/plot](https://github.com/observablehq/plot) | [@observablehq/plot](https://www.npmjs.com/package/@observablehq/plot) | 2026-12-12 | 0.6.19, 2026-11-05 | 2 | 256 / 121 | 4 | 1.4 M |

All are licensed MIT, except ECharts (Apache-2.0) and Plot (ISC), all permissive. Every React package lists
React 19 in its peer range, and every package ships its own TypeScript types (from each installed
`package.json`).

## Community recommendation

**Diabetes and health-data projects** (dependencies read from each project's manifest on 2026-12-22):

- **Nightscout** ([cgm-remote-monitor `package.json`](https://github.com/nightscout/cgm-remote-monitor/blob/master/package.json)):
  `d3` ^7.9.0 for the main chart, which is hand-built on D3, plus `flot` ^0.8.3 for some reports. This is the
  approach we just moved away from.
- **Tidepool** ([blip `package.json`](https://github.com/tidepool-org/blip/blob/develop/package.json),
  [viz `package.json`](https://github.com/tidepool-org/viz/blob/develop/package.json)): D3 modules
  (`d3-scale`, `d3-shape`, `d3-time`, …), **Victory** 37 and `plotly.js-basic-dist-min`. Its daily charts are
  custom D3 (the same building blocks visx wraps).
- **xDrip+** ([`app/build.gradle`](https://github.com/NightscoutFoundation/xDrip/blob/master/app/build.gradle)):
  HelloCharts, a native Android library. AndroidAPS, Loop and LoopFollow are native (Android/iOS) as well, so
  their libraries don't apply to a web UI and were **not checked** in detail.
- None of the diabetes projects checked uses any of the seven candidates directly. The open-source web UIs
  build on D3, which is what visx and Nivo wrap and Recharts uses for scales.

**General React guidance** (secondary sources, mixed quality, several are vendor blogs; checked 2026-12-22):
the guides agree that Recharts is the common default for React dashboards, that ECharts (canvas) is the pick
for very large data sets, and that visx is the low-level option for full control at the cost of more code.

- [LogRocket: top React chart libraries](https://blog.logrocket.com/top-5-react-chart-libraries/)
- [TanStack Charts: library comparison](https://tanstack.com/charts/latest/docs/comparison)
- [DEV: top React chart libraries for 2026](https://dev.to/basecampxd/top-7-react-chart-libraries-for-2026-features-use-cases-and-benchmarks-412c)
- [Databrain: the best React chart libraries for 2026](https://www.usedatabrain.com/blog/react-chart-libraries)
- Recharts accessibility: [discussion #4484](https://github.com/recharts/recharts/discussions/4484) and
  [discussion #4662](https://github.com/recharts/recharts/discussions/4662) (VoiceOver and keyboard navigation)
- ECharts accessibility: [handbook, Web Accessibility](https://echarts.apache.org/handbook/en/best-practices/aria)

## Interactivity follow-up

The first round measured first renders only. The glucose chart also has to zoom and pan through 14 days, so a
second spike tested interaction for three candidates: **Apache ECharts 6.1.0** (canvas, tree-shaken
`echarts/core`), **uPlot 1.6.32** and **Recharts 3.11.3**. It lives on the branch `spike/302-chart-interaction`,
which is not meant to be merged:

- [`web/spike/RESULTS.md`](https://github.com/jozzi05/t1scout/blob/spike/302-chart-interaction/web/spike/RESULTS.md):
  full results, method and fairness notes;
- [`web/spike/measurements.json`](https://github.com/jozzi05/t1scout/blob/spike/302-chart-interaction/web/spike/measurements.json)
  (every run) and [`web/spike/measure.mjs`](https://github.com/jozzi05/t1scout/blob/spike/302-chart-interaction/web/spike/measure.mjs)
  (the script);
- [`web/spike/screenshots/`](https://github.com/jozzi05/t1scout/tree/spike/302-chart-interaction/web/spike/screenshots):
  all three libraries side by side, desktop and phone, light and dark.

### What was tested

- **Same data:** generated only (seeded), 14 days × 5 min = 4032 readings, all loaded, starting at the latest 24 h.
- **Gestures:** drag pan, wheel zoom (desktop), two-finger pinch and one-finger pan (phone), a range slider
  (window drag and grip resize), hover and tap tooltips, and 3 h / 24 h / 14 d presets.
- **Recharts:** zoom and pan exist on its main branch but in no published version, so it was tested with its
  built-in Brush plus the same custom gesture code as uPlot.
- **Profiles:** desktop (1280 × 900, no throttling) and a phone stand-in (Playwright's Pixel 7 profile with 4× CPU
  throttling), in headless Chromium with software rendering.
- **Numbers:** medians of 5 runs per scenario. Each gesture is 60 input moves over 1 s. "Dropped" counts missed
  60 Hz frames during that second.
- **Styles:** a clean style and a "fancy" one (glow, range-coloured fading area, pulsing latest reading, frosted
  tooltip, animated transitions).

### Measured

Clean style:

| Measure | Profile | ECharts | uPlot | Recharts |
|---|---|---|---|---|
| Pan: dropped frames (window updates/s) | desktop | 0 (51) | 0 (51) | 0 (51) |
| | phone, 4× CPU | 26 (20) | 0 (46) | 37 (11) |
| Zoom (wheel / pinch): dropped frames | desktop | 0 | 0 | 0 |
| | phone, 4× CPU | 42 | 7 | 34 |
| Range slider, window drag: dropped frames | desktop | 0 | 0 | 1 |
| | phone, 4× CPU | 19 | 7 | 26 |
| Range slider, grip drag: dropped frames | phone, 4× CPU | 16 | 12 | 22 |
| Tooltip latency, median | desktop | 15.3 ms | 14.3 ms | 28.7 ms |
| | phone, 4× CPU | 43.4 ms | 24.9 ms | 48.8 ms |
| Tap, input to next paint, median | phone, 4× CPU | 56 ms | 32 ms | 40 ms |
| Added gzip (lazy chunk, slider and both styles included) | | 192.8 kB | 27.5 kB | 125.5 kB |

- **On desktop all three hold 60 fps** in every gesture. The differences are on the throttled phone: ECharts' slow
  frames took 50 ms in pan and 67 ms in pinch (p95), and it showed 20 window updates per second in pan against
  uPlot's 46. uPlot stayed close to 60 fps. Recharts was slowest because every frame re-renders the SVG through
  React.
- **CSP:** every page ran under the exact policy from `crates/t1scout/src/ui.rs` through all gestures, sliders,
  tooltips, themes and both styles: 0 violations and 0 failed requests in all three libraries. Tooltips used our
  own content with classes only. An HTML tooltip with a `style` attribute would be blocked.
- **Gesture correctness:** every run moved the window by the same amount in all three libraries, and the page
  never scrolled or zoomed during a gesture.
- **The fancy style is expensive everywhere on the phone** (for example ECharts pan 26 → 60 dropped frames, uPlot
  0 → 30), and on desktop ECharts and Recharts started dropping frames in zoom and slider drags. It also breaks
  several data graphics rules (colour-only range encoding, tooltip contrast that depends on the background).
  The fancy ECharts style also did not look right. **The full fancy style is not adopted**; the decision below
  keeps a cheap subset.

Built in or ours:

| | ECharts 6.1 | uPlot 1.6 | Recharts 3.11.3 |
|---|---|---|---|
| Wheel zoom, drag pan, pinch | built in (dataZoom inside) | custom (about 120 lines) | custom (same code) |
| Range slider with overview | built in (dataZoom slider) | custom (about 180 lines plus 80 lines of CSS) | Brush built in |
| Tooltip | built in; content from our formatter | data built in, box custom | built in, our content component |
| Target band, threshold lines | built in (markArea, markLine) | custom draw hooks | built in |
| Down-sampling | LTTB built in | not needed | none |
| Animations | built in, off under reduced motion | custom easing for presets only | partly |
| Slider keyboard or screen reader access | none | none | none |

### Not measured

- Real phones, Safari / iOS and Firefox. CPU throttling in headless Chromium without a GPU stands in for a phone.
  A real GPU favours the canvas libraries (ECharts, uPlot) more than this setup does.
- Trackpad pinch, smooth-scroll wheels, momentum or fling on touch, and desktop under CPU throttling.
- Memory use.
- Keyboard and screen reader behaviour: read from the libraries' docs and the rendered DOM, not tested with a
  screen reader.

The spike's own write-up recommended uPlot, for its phone frame rate and size, with ECharts as the fallback when
built-ins matter more.

![Clean style, desktop light: ECharts, uPlot and Recharts](https://raw.githubusercontent.com/jozzi05/t1scout/spike/302-chart-interaction/web/spike/screenshots/clean-desktop-light.png)

## Decision: uPlot (maintainer, 2026-12-24)

**uPlot** for all charts in the app: one library, not a mix. ADR 0004 records it in its own PR.

ECharts was chosen first, the same day, for its built-in slider and animations. It was reversed after trying
both spike pages again by hand: uPlot's pan, zoom and animations felt smoother, especially on a phone.

Why:

1. **Smoothness on a phone.** On the throttled phone profile uPlot held 60 fps in pan (0 dropped frames, 46
   window updates per second) and nearly in pinch (7 dropped), where ECharts dropped 26 and 42 frames (about 34
   and 18 fps, with 20 window updates per second in pan). Its tooltip was faster too (24.9 ms against
   43.4 ms). Hands-on, the difference matches the numbers.
2. **Size.** About 27 kB gzip with the slider and styles, against about 193 kB for ECharts.
3. **The overview slider.** The spike's uPlot slider (an overview coloured by range, with a time-in-range strip
   under it) is the look the maintainer wants, and it already exists as prototype code.

Accepted costs and how each is handled:

- **Our own gesture and slider code.** Wheel zoom, drag pan and pinch are about 120 lines; the overview slider
  is about 210 lines (180 without comments) plus about 80 lines of CSS. Both are adapted from uPlot's official
  demos (`zoom-wheel`, `zoom-touch`, `zoom-ranger` and `zoom-ranger-grips`). In #192 they stay small, live in the
  chart's catalog folder and get tests. The built-in alternative (ECharts' dataZoom) is the one that was too
  slow on the phone.
- **One maintainer, no release in 21 months** (last 1.6.32, 2025-03; commits continue). The library is small
  and has no runtime dependencies, so it can be forked and kept by us if it stops being maintained.
- **Canvas colours.** The canvas can't read CSS variables. Colours are resolved from the theme tokens in
  JavaScript at runtime, and the chart is redrawn when the colour scheme, theme or contrast setting changes.
- **No forced colours.** Canvas pixels ignore `forced-colors`. Under `forced-colors: active` the chart draws
  with system colours (`CanvasText`, `Canvas`, `GrayText`) instead of the tokens, and range is still told by
  shape. The text summary and table follow forced colours natively.
- **No built-in accessibility.** The chart is `aria-hidden`. Our text summary and data table carry the data, as
  the [data graphics rules](../process/review-frontend.md) require. Marks keep shape plus colour. Presets and
  earlier/later steps are catalog buttons, because neither the slider nor the gestures can be reached by
  keyboard or screen reader (true of every library tested).
- **No built-in tooltip box, band or threshold lines.** uPlot gives the data under the cursor; the tooltip box
  and the draw hooks for the band, threshold lines and shaped marks are ours, built with classes and
  `textContent` only, so the CSP stays unchanged (measured: 0 violations).

**Style.** The clean style, plus a cheap subset of the spike's fancy style:

- the overview time-in-range strip and the range-coloured slider;
- the line coloured by range;
- night shading and a "now" line;
- a dot on the latest reading that pulses briefly (at most three times) when a new reading arrives, as a CSS
  overlay rather than canvas drawing;
- animated jumps between presets (a short easing, cancelled by any input).

The pulse and the preset animation are off under `prefers-reduced-motion`. Range colour on the line, the strip
and the overview is colour only, so the band, dashed thresholds, shaped marks at 3 h and the text summary carry
range and time in range. The expensive effects are left out: glow, the blurred (frosted) tooltip, the gradient
area fill and the smoothed (spline) line. They cost the most phone frame time and lower contrast. Details of the
look are refined later, in #192 and after.

## First-round recommendation (superseded)

Kept as written on 2026-12-22. Superseded by the decision above.

**Recharts**, with **visx** as the runner-up. The maintainer decides; ADR 0004 is updated in its own PR
afterwards.

Why Recharts:

1. **It addresses the feedback on #296.** The band, thresholds, axes and ticks are library components with
   finished defaults, not our drawing code. The screenshots look like a standard chart with very little
   styling code (30 lines in the prototype).
2. **It fits our rules without workarounds.** It renders SVG, so the theme tokens go in as `var(--color-*)`, and
   light/dark, the `prefers-contrast` theme and `forced-colors` follow the CSS with no JavaScript. Shaped marks
   come from `shape`, and the chart can be `aria-hidden` (with `accessibilityLayer={false}`). The review
   standard's SVG geometry rules apply directly. It passes the strict CSP (measured).
3. **It is the healthiest project here**, with 12 stable releases in 12 months, daily commits and a team rather
   than one person. It is also the community default for React, so people know it.
4. **It reads like our code**: JSX components with typed props, which suits the catalog approach.

The costs to accept: **+111.9 kB gzip** (measured), so the chart page should be lazy-loaded. A **130 ms** first
render at 14 days on a desktop (measured), which should be checked on a phone in #192. If it is too slow there,
down-sample the 14-day series before rendering (for example to one point per 15 min).

Why visx is the runner-up: it is the best technical fit (smallest SVG option at +23.9 kB, 30 ms at 14 d,
complete control for the review standard). But the look and the axis details are ours to build, which is close
to what was rejected. Its release cadence is also slow. Choose it if bundle size or phone performance turns out
to matter more than ready-made defaults.

Not recommended:

- **ECharts:** the biggest bundle, and it is canvas (tokens resolved in JavaScript, no `forced-colors`). Worth
  revisiting only if zoom or brushing over months of data becomes a requirement.
- **uPlot:** the fastest and smallest, but canvas, hand-drawn marks and one maintainer.
- **Chart.js:** canvas, and depends on a slow-moving plugin.
- **Nivo:** one maintainer, no release in 19 months.
- **Observable Plot:** fails the CSP.

## Side finding: forced colour scheme in production builds

In the spike's production build (same Vite + Tailwind CSS plugins as the app), Lightning CSS turns
`light-dark()` into a polyfill with `--lightningcss-light`/`--lightningcss-dark` variables. The theme tokens are
declared on `:root`, so they resolve there. A `data-color-scheme="dark"` on a **nested** element then changes
`color-scheme` but not the token colours (measured: the computed background stayed light). It works on
`<html>`. Vitest runs the dev server, which may explain why tests don't see it. This was not checked against
the app's own `dist/`. It is worth a separate issue if the app forces a scheme on a subtree anywhere.
