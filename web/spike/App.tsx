// The interactive glucose chart test page for #302: ECharts, uPlot and Recharts side by side on synthetic data.

import {
  lazy,
  Suspense,
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentType,
} from 'react';

import type { GlucoseUnit } from '../src/glucose/format';
import type { ChartProps, WindowRequest } from './charts/types';
import {
  axisLabel,
  clampWindow,
  DATA_END,
  DATA_START,
  HOUR,
  latest,
  makeSeries,
  type TimeWindow,
} from './data';
import { FANCY, FANCY_ITEMS, NOTES, RULE_BREAKS, type Lib } from './notes';
import type { Style } from './style';
import { cssVarColors, resolvedColors } from './theme';

declare global {
  interface Window {
    __spike: {
      violations: string[];
      window?: TimeWindow;
      windowUpdates: number;
      ready: Partial<Record<Lib, boolean>>;
    };
  }
}

// One lazy chunk per library, so the build shows what each one adds (gzip) and only the open tab is loaded.
const CHARTS: Record<Lib, ComponentType<ChartProps>> = {
  echarts: lazy(() => import('./charts/echarts').then((m) => ({ default: m.Chart }))),
  uplot: lazy(() => import('./charts/uplot').then((m) => ({ default: m.Chart }))),
  recharts: lazy(() => import('./charts/recharts').then((m) => ({ default: m.Chart }))),
};
const LIBS: Lib[] = ['echarts', 'uplot', 'recharts'];
type Tab = Lib | 'all';
type Theme = 'light' | 'dark';

const params = new URLSearchParams(location.search);
const pick = <T extends string>(key: string, options: readonly T[], fallback: T): T => {
  const v = params.get(key);
  return options.find((o) => o === v) ?? fallback;
};
const initialTab = pick<Tab>('lib', ['echarts', 'uplot', 'recharts', 'all'], 'echarts');
const initialTheme = pick<Theme>('theme', ['light', 'dark'], 'light');
const initialUnit = pick<GlucoseUnit>('unit', ['mg/dL', 'mmol/L'], 'mg/dL');
const initialStyle = pick<Style>('style', ['clean', 'fancy'], 'clean');

const HEIGHT = 340;
const PRESETS = [
  { label: '3 h', hours: 3 },
  { label: '24 h', hours: 24 },
  { label: '3 d', hours: 72 },
  { label: '14 d', hours: 24 * 14 },
] as const;

function setUrl(key: string, value: string) {
  const url = new URL(location.href);
  url.searchParams.set(key, value);
  // Sandboxed hosts (e.g. a static preview frame) may refuse history changes; deep links are a convenience.
  try {
    history.replaceState(null, '', url);
  } catch {
    /* ignore */
  }
}

function spanText(w: TimeWindow): string {
  const mins = Math.round((w.end - w.start) / 60_000);
  const h = Math.floor(mins / 60);
  const d = Math.floor(h / 24);
  const span =
    d >= 2
      ? `${String(Math.round((h / 24) * 10) / 10)} d`
      : `${String(h)} h ${String(mins % 60)} min`;
  return `${span} · ${axisLabel(w.start, 3 * 24 * HOUR)} ${axisLabel(w.start, 0)} – ${axisLabel(w.end, 3 * 24 * HOUR)} ${axisLabel(w.end, 0)}`;
}

function Toggle({
  pressed,
  onPress,
  children,
  testId,
}: {
  pressed: boolean;
  onPress: () => void;
  children: string;
  testId: string;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      data-testid={testId}
      onClick={onPress}
      className="rounded-md border border-border px-3 py-1.5 text-sm text-on-surface aria-pressed:bg-primary aria-pressed:text-on-primary"
    >
      {children}
    </button>
  );
}

function Button({
  onPress,
  children,
  testId,
}: {
  onPress: () => void;
  children: string;
  testId: string;
}) {
  return (
    <button
      type="button"
      data-testid={testId}
      onClick={onPress}
      className="rounded-md border border-border px-3 py-1.5 text-sm text-on-surface"
    >
      {children}
    </button>
  );
}

function Notes({ lib }: { lib: Lib }) {
  const n = NOTES[lib];
  return (
    <div className="mt-3 grid gap-2 text-sm text-on-surface md:grid-cols-3">
      {(
        [
          ['Built in', n.builtIn],
          ['Custom code here', n.custom],
          ['Not possible / missing', n.missing],
        ] as const
      ).map(([title, items]) => (
        <section key={title} aria-label={`${n.name}: ${title}`}>
          <h3 className="font-semibold">{title}</h3>
          <ul className="list-disc ps-5 text-muted">
            {items.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}

function FancyTable() {
  return (
    <section className="mt-6 text-sm" aria-labelledby="fancy-title">
      <h2 id="fancy-title" className="text-lg font-semibold">
        Fancy style (?style=fancy): built in, custom or not possible
      </h2>
      <div className="overflow-x-auto">
        <table className="mt-2 w-full border-collapse text-start">
          <thead>
            <tr className="border-b border-border">
              <th scope="col" className="py-1 pe-3 text-start">
                Item
              </th>
              {LIBS.map((lib) => (
                <th key={lib} scope="col" className="py-1 pe-3 text-start">
                  {NOTES[lib].name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {FANCY_ITEMS.map((item) => (
              <tr key={item} className="border-b border-border align-top">
                <th scope="row" className="py-1 pe-3 text-start font-semibold">
                  {item}
                </th>
                {LIBS.map((lib) => {
                  const cell = FANCY[lib][item];
                  return (
                    <td key={lib} className="py-1 pe-3">
                      <span className="font-semibold">{cell.kind}</span>
                      <span className="text-muted">: {cell.how}</span>
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <h3 className="mt-4 font-semibold">Where the fancy style breaks the data-graphics rules</h3>
      <ul className="list-disc ps-5 text-muted">
        {RULE_BREAKS.map((r) => (
          <li key={r}>{r}</li>
        ))}
      </ul>
    </section>
  );
}

function ChartCard({
  lib,
  width,
  request,
  series,
  colors,
  style,
}: {
  style: Style;
  lib: Lib;
  width: number;
  request: WindowRequest;
  series: ReturnType<typeof makeSeries>;
  colors: { css: ReturnType<typeof cssVarColors>; resolved: ReturnType<typeof cssVarColors> };
}) {
  const [win, setWin] = useState<TimeWindow>(request);
  const onWindowChange = useCallback(
    (w: TimeWindow) => {
      const prev = window.__spike.window;
      if (!prev || prev.start !== w.start || prev.end !== w.end) window.__spike.windowUpdates++;
      window.__spike.window = w;
      window.__spike.ready[lib] = true;
      setWin(w);
    },
    [lib],
  );
  const Chart = CHARTS[lib];
  return (
    <figure
      className="rounded-lg border border-border bg-surface-raised p-3"
      data-testid={`card-${lib}`}
    >
      <figcaption className="mb-2 flex flex-wrap items-baseline justify-between gap-2">
        <span className="font-semibold">{NOTES[lib].name}</span>
        <span className="text-sm text-muted" data-testid={`readout-${lib}`} aria-live="off">
          {spanText(win)}
        </span>
      </figcaption>
      <div data-testid={`chart-${lib}`}>
        <Suspense fallback={<div className="text-sm text-muted">Loading {NOTES[lib].name}…</div>}>
          <Chart
            series={series}
            colors={colors.css}
            resolved={colors.resolved}
            request={request}
            onWindowChange={onWindowChange}
            width={width}
            height={HEIGHT}
            style={style}
          />
        </Suspense>
      </div>
      <p className="mt-1 text-sm text-muted">
        Synthetic data: 14 days of 5-minute readings (4032). Target band {series.targetLow}–
        {series.targetHigh}, low {series.low}, high {series.high} {series.unit}.
      </p>
      <Notes lib={lib} />
    </figure>
  );
}

export function App() {
  const [tab, setTab] = useState<Tab>(initialTab);
  const [theme, setTheme] = useState<Theme>(initialTheme);
  const [unit, setUnit] = useState<GlucoseUnit>(initialUnit);
  const [style, setStyle] = useState<Style>(initialStyle);
  const [request, setRequest] = useState<WindowRequest>({ ...latest(24), seq: 0 });
  const [width, setWidth] = useState(0);
  const [colors, setColors] = useState<{
    css: ReturnType<typeof cssVarColors>;
    resolved: ReturnType<typeof cssVarColors>;
  } | null>(null);
  const hostRef = useRef<HTMLDivElement>(null);
  const series = useMemo(() => makeSeries(unit), [unit]);

  // On <html>: in a production build Lightning CSS polyfills light-dark() with variables resolved at :root.
  // Canvas libraries need concrete colours, resolved once per theme.
  useLayoutEffect(() => {
    document.documentElement.dataset.colorScheme = theme;
    if (hostRef.current)
      setColors({ css: cssVarColors(), resolved: resolvedColors(hostRef.current) });
  }, [theme]);

  useLayoutEffect(() => {
    const el = hostRef.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => {
      if (entry) setWidth(Math.floor(entry.contentRect.width));
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
    };
  }, []);

  const go = (w: TimeWindow) => {
    setRequest((r) => ({ ...clampWindow(w), seq: r.seq + 1 }));
  };
  // The window the chart last reported. In the "all" tab that is whichever chart changed last (fine for a
  // spike; the measurements use single-library tabs).
  const current = () => window.__spike.window ?? request;
  const pan = (dir: -1 | 1) => {
    const w = current();
    const d = ((w.end - w.start) / 2) * dir;
    go({ start: w.start + d, end: w.end + d });
  };
  const switchTab = (t: Tab) => {
    // The newly mounted chart starts at the window the previous one showed.
    go(current());
    setTab(t);
    setUrl('lib', t);
  };

  const shown = tab === 'all' ? LIBS : [tab];
  const columns = tab === 'all' && width >= 1400 ? 3 : 1;
  // Card padding + border: 26 px; grid gap: 16 px.
  const chartWidth = Math.floor((width - (columns - 1) * 16) / columns) - 26;

  return (
    <main className="min-h-screen bg-surface p-4 font-body text-on-surface">
      <h1 className="text-xl font-semibold">Interactive glucose chart spike (#302)</h1>
      <p className="mb-3 text-sm text-muted">
        Synthetic data only. Wheel or pinch to zoom, drag or swipe to pan, hover or tap for a
        tooltip.
      </p>
      <div className="mb-3 flex flex-wrap gap-2" role="group" aria-label="Library">
        {([...LIBS, 'all'] as const).map((t) => (
          <Toggle
            key={t}
            testId={`tab-${t}`}
            pressed={tab === t}
            onPress={() => {
              switchTab(t);
            }}
          >
            {t === 'all' ? 'All side by side' : NOTES[t].name}
          </Toggle>
        ))}
      </div>
      <div className="mb-3 flex flex-wrap gap-2">
        <div className="flex gap-2" role="group" aria-label="Visible range">
          {PRESETS.map((p) => (
            <Button
              key={p.label}
              testId={`preset-${String(p.hours)}`}
              onPress={() => {
                go(latest(p.hours));
              }}
            >
              {p.label}
            </Button>
          ))}
          <Button
            testId="reset"
            onPress={() => {
              go(latest(24));
            }}
          >
            Reset zoom
          </Button>
          <Button
            testId="pan-earlier"
            onPress={() => {
              pan(-1);
            }}
          >
            ← Earlier
          </Button>
          <Button
            testId="pan-later"
            onPress={() => {
              pan(1);
            }}
          >
            Later →
          </Button>
        </div>
        <div className="flex gap-2" role="group" aria-label="Theme">
          <Toggle
            testId="theme-dark"
            pressed={theme === 'dark'}
            onPress={() => {
              const t = theme === 'dark' ? 'light' : 'dark';
              setTheme(t);
              setUrl('theme', t);
            }}
          >
            Dark
          </Toggle>
        </div>
        <div className="flex gap-2" role="group" aria-label="Style">
          {(['clean', 'fancy'] as const).map((st) => (
            <Toggle
              key={st}
              testId={`style-${st}`}
              pressed={style === st}
              onPress={() => {
                // The rebuilt charts start at the window shown now.
                go(current());
                setStyle(st);
                setUrl('style', st);
              }}
            >
              {st === 'clean' ? 'Clean' : 'Fancy'}
            </Toggle>
          ))}
        </div>
        <div className="flex gap-2" role="group" aria-label="Unit">
          {(['mg/dL', 'mmol/L'] as const).map((u) => (
            <Toggle
              key={u}
              testId={`unit-${u === 'mg/dL' ? 'mgdl' : 'mmol'}`}
              pressed={unit === u}
              onPress={() => {
                setUnit(u);
                setUrl('unit', u);
              }}
            >
              {u}
            </Toggle>
          ))}
        </div>
      </div>
      <div ref={hostRef} className={columns === 3 ? 'grid grid-cols-3 gap-4' : 'grid gap-4'}>
        {colors &&
          width > 0 &&
          shown.map((lib) => (
            <ChartCard
              key={lib}
              lib={lib}
              width={chartWidth}
              request={request}
              series={series}
              colors={colors}
              style={style}
            />
          ))}
      </div>
      <FancyTable />
      <p className="mt-4 text-sm text-muted">
        Data range {axisLabel(DATA_START, 3 * 24 * HOUR)} – {axisLabel(DATA_END, 3 * 24 * HOUR)}{' '}
        (UTC). Timings and method: web/spike/RESULTS.md.
      </p>
    </main>
  );
}
