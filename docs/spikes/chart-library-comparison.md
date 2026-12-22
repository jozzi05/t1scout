# Chart library comparison for the glucose chart

Spike for #302. Follows the review of the hand-built SVG chart on #296. The chart component itself stays #192.
Checked and measured on 2026-12-22.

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

## Recommendation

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
