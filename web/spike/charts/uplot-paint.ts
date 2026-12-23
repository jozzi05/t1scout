// Canvas paint helpers for the uPlot charts: gradients from resolved theme tokens and the time-in-range strip.
import type uPlot from 'uplot';

import type { Point, Series } from '../data';
import { areaAlpha, rangeStops } from '../style';
import { withAlpha, type Colors } from '../theme';

/** A vertical gradient over the plot area (canvas pixels). */
function vertical(u: uPlot) {
  return u.ctx.createLinearGradient(0, u.bbox.top, 0, u.bbox.top + u.bbox.height);
}

/** Clean style: the accent colour fading from 22 % to 0 towards the bottom. */
export const softFill = (c: Colors) => (u: uPlot) => {
  const g = vertical(u);
  g.addColorStop(0, withAlpha(c.accent, 0.22));
  g.addColorStop(1, withAlpha(c.accent, 0));
  return g;
};

/** Fancy style: line coloured by glucose range (hard stops at the thresholds). */
export const rangeStroke = (s: Series, c: Colors) => (u: uPlot) => {
  const g = vertical(u);
  for (const { offset, range } of rangeStops(s)) g.addColorStop(offset, c.range[range]);
  return g;
};

/** Fancy style: area coloured by range, fading towards the bottom, transparent below the target range. */
export const rangeFill = (s: Series, c: Colors, max: number) => (u: uPlot) => {
  const g = vertical(u);
  for (const { offset, range } of rangeStops(s))
    g.addColorStop(offset, withAlpha(c.range[range], areaAlpha(offset, range, max)));
  return g;
};

/** Fancy slider: a strip under the overview, one coloured run per stretch of readings in the same range. */
export function tirStrip(u: uPlot, pts: Point[], c: Colors) {
  const ctx = u.ctx;
  const h = 5 * devicePixelRatio;
  const y = u.bbox.top + u.bbox.height + 2 * devicePixelRatio;
  let i = 0;
  while (i < pts.length) {
    const p = pts[i];
    if (!p) break;
    let j = i + 1;
    while (j < pts.length && pts[j]?.range === p.range) j++;
    const x0 = u.valToPos(p.t, 'x', true);
    const x1 = u.valToPos(pts[j - 1]?.t ?? p.t, 'x', true) + 1;
    ctx.fillStyle = c.range[p.range];
    ctx.fillRect(x0, y, Math.max(1, x1 - x0), h);
    i = j;
  }
}
