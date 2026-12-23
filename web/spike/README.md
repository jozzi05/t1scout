# Interactive glucose chart spike (#302)

Throwaway test page that compares interactive glucose charts side by side: **Apache ECharts** (canvas,
tree-shaken), **uPlot** and **Recharts 3.11.3** (latest release; its zoom/pan API is not released yet, so it
gets its Brush plus the same custom gesture code as uPlot). It is a separate Vite page and not part of the app
bundle. All data is generated (seeded, 14 days of 5-minute readings); there is no real health data here.

Results and method: [RESULTS.md](RESULTS.md).

## Try it

From `web/` (after `pnpm install`):

```bash
pnpm spike:interaction            # dev server on 0.0.0.0:5180 (hot reload, no CSP)
pnpm spike:interaction:build      # type check + static build into spike/dist/
pnpm spike:interaction:preview    # serves spike/dist on 0.0.0.0:5181 with the app's Content Security Policy
pnpm spike:interaction:measure    # Playwright measurements on spike/dist (optional: number of runs, default 5)
node spike/screenshots.mjs        # side-by-side screenshots into spike/screenshots/ (clean and fancy)
```

Both servers listen on all interfaces, so a phone on the same network can open `http://<host>:5180/`, or forward
the port over SSH (`ssh -L 5180:localhost:5180 <host>`) and open `http://localhost:5180/`. Only synthetic data is
served, but the dev server can serve other files under `web/` too: prefer `preview` on shared networks.

URL parameters for deep links: `?lib=echarts|uplot|recharts|all&theme=light|dark&unit=mg/dL|mmol/L&style=clean|fancy`.

The measurement script takes optional filters as environment variables (comma lists), for example
`LIBS=uplot STYLES=fancy PROFILES=phone`.

## What's on the page

- Tabs per library, or all three side by side.
- Clean or Fancy style (all three libraries). Clean is the baseline; Fancy tries range-coloured lines, glow,
  a pulsing latest reading, night shading, a frosted tooltip, a fancier slider and animated transitions. The
  table under the charts says per library what was built in, custom or not possible.
- A range slider under every chart: ECharts dataZoom slider, our uPlot slider (`charts/uplot-ranger.ts`) and the
  Recharts Brush.
- 3 h / 24 h / 3 d / 14 d presets (latest N hours), Reset zoom (24 h), Earlier / Later (pan by half a window; the
  keyboard path to panning), dark theme and mg/dL ↔ mmol/L toggles.
- Mouse: wheel to zoom around the cursor, drag to pan, hover for a tooltip. Touch: pinch to zoom, one finger to
  pan, tap for a tooltip.
- At 3 h or less the line turns into shaped marks (▼ below target, ● in range, ▲ above target).
- Under each chart: what the library does itself, what needed custom code here, and what is missing.

## Files

| File                  | What                                                                                     |
| --------------------- | ---------------------------------------------------------------------------------------- |
| `App.tsx`, `main.tsx` | The page: controls, lazy-loaded chart per library (one chunk each, for the size numbers) |
| `charts/*.tsx`        | One component per library, same props (`charts/types.ts`)                                |
| `charts/uplot-*.ts`   | uPlot range slider (adapted from uPlot’s zoom-ranger-grips demo) and canvas gradients    |
| `style.ts`            | Clean / Fancy: tooltip card, range gradient stops, night bands, preset easing            |
| `gestures.ts`         | Wheel / drag / pinch zoom and pan for libraries without it (uPlot, Recharts 3.11.3)      |
| `data.ts`             | Seeded synthetic readings, thresholds, window helpers                                    |
| `theme.ts`            | Theme tokens: `var(--…)` for SVG, resolved `rgba()` for canvas                           |
| `notes.ts`            | Per-library notes shown on the page                                                      |
| `csp.ts`              | Records CSP violations in the page                                                       |
| `measure.mjs`         | Playwright measurements (frame times, tooltip latency, CSP, gzip size)                   |
| `screenshots.mjs`     | Side-by-side screenshots used in RESULTS.md                                              |
