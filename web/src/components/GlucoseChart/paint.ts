// Canvas drawing for the uPlot draw hooks: bands, dashed lines, range shapes and the range-coloured
// gradient. uPlot has no mark areas, mark lines or custom symbols; its demos draw these in hooks the same way.
// All geometry is in canvas (device) pixels: `valToPos(…, true)` and `pxRatio()`.
import type uPlot from 'uplot';

import { CHART_SIZES } from '../Chart/theme';
import type { TimeWindow } from '../Chart/timeWindow';
import type { MarkPath } from '../Marks/glucoseMarkPaths';

/** Size of the box the mark paths are drawn in (`glucoseMarkPaths.ts`). */
const MARK_BOX = 20;

/** Canvas pixels per CSS pixel (uPlot sizes its canvas by the same ratio). */
export function pxRatio(): number {
  return globalThis.devicePixelRatio || 1;
}

/** Runs `draw` with the context clipped to the plot area. */
export function inPlot(u: uPlot, draw: (ctx: CanvasRenderingContext2D) => void): void {
  const { ctx, bbox } = u;
  ctx.save();
  ctx.beginPath();
  ctx.rect(bbox.left, bbox.top, bbox.width, bbox.height);
  ctx.clip();
  draw(ctx);
  ctx.restore();
}

/** A vertical gradient over the plot area with the given stops (0 = top, 1 = bottom). */
export function verticalGradient(
  u: uPlot,
  stops: readonly { offset: number; color: string }[],
): CanvasGradient {
  const gradient = u.ctx.createLinearGradient(0, u.bbox.top, 0, u.bbox.top + u.bbox.height);
  for (const stop of stops) {
    gradient.addColorStop(stop.offset, stop.color);
  }
  return gradient;
}

/** Fills the plot area's full height over each time window. */
export function fillTimeBands(u: uPlot, bands: readonly TimeWindow[], color: string): void {
  const { ctx, bbox } = u;
  ctx.fillStyle = color;
  for (const band of bands) {
    const left = u.valToPos(band.start, 'x', true);
    const right = u.valToPos(band.end, 'x', true);
    ctx.fillRect(left, bbox.top, right - left, bbox.height);
  }
}

/** Fills the plot area's full width between two glucose values. */
export function fillValueBand(u: uPlot, from: number, to: number, color: string): void {
  const top = u.valToPos(Math.max(from, to), 'y', true);
  const bottom = u.valToPos(Math.min(from, to), 'y', true);
  u.ctx.fillStyle = color;
  u.ctx.fillRect(u.bbox.left, top, u.bbox.width, bottom - top);
}

function dashed(ctx: CanvasRenderingContext2D, color: string, draw: () => void): void {
  const ratio = pxRatio();
  ctx.strokeStyle = color;
  ctx.lineWidth = CHART_SIZES.stroke * ratio;
  ctx.setLineDash([CHART_SIZES.dash * ratio, CHART_SIZES.dash * ratio]);
  ctx.beginPath();
  draw();
  ctx.stroke();
  ctx.setLineDash([]);
}

/** A dashed horizontal line across the plot at a glucose value. */
export function valueLine(u: uPlot, value: number, color: string): void {
  const y = Math.round(u.valToPos(value, 'y', true));
  dashed(u.ctx, color, () => {
    u.ctx.moveTo(u.bbox.left, y);
    u.ctx.lineTo(u.bbox.left + u.bbox.width, y);
  });
}

/** A dashed vertical line down the plot at a time. */
export function timeLine(u: uPlot, at: number, color: string): void {
  const x = Math.round(u.valToPos(at, 'x', true));
  dashed(u.ctx, color, () => {
    u.ctx.moveTo(x, u.bbox.top);
    u.ctx.lineTo(x, u.bbox.top + u.bbox.height);
  });
}

const pathCache = new Map<string, Path2D>();

/**
 * One mark shape centred on `(x, y)` (canvas pixels), `CHART_SIZES.mark` CSS px wide: filled, or outlined
 * with a `CHART_SIZES.stroke` CSS px line whatever the scale.
 */
export function drawMark(
  ctx: CanvasRenderingContext2D,
  mark: MarkPath,
  x: number,
  y: number,
  color: string,
): void {
  let path = pathCache.get(mark.d);
  if (!path) {
    path = new Path2D(mark.d);
    pathCache.set(mark.d, path);
  }
  const scale = (CHART_SIZES.mark * pxRatio()) / MARK_BOX;
  ctx.save();
  ctx.translate(x - (MARK_BOX / 2) * scale, y - (MARK_BOX / 2) * scale);
  ctx.scale(scale, scale);
  if (mark.outlined) {
    ctx.strokeStyle = color;
    ctx.lineWidth = (CHART_SIZES.stroke * pxRatio()) / scale;
    ctx.lineJoin = 'round';
    ctx.stroke(path);
  } else {
    ctx.fillStyle = color;
    ctx.fill(path);
  }
  ctx.restore();
}
