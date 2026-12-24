// Type-only imports: no ECharts code ends up in the modules that use these types.
import type { LineSeriesOption, ScatterSeriesOption } from 'echarts/charts';
import type {
  DataZoomComponentOption,
  GridComponentOption,
  TooltipComponentOption,
  VisualMapComponentOption,
} from 'echarts/components';
import type { ComposeOption } from 'echarts/core';

/** Options of the parts registered in EChart.tsx. */
export type ChartOption = ComposeOption<
  | LineSeriesOption
  | ScatterSeriesOption
  | GridComponentOption
  | TooltipComponentOption
  | DataZoomComponentOption
  | VisualMapComponentOption
>;

/** The actions callers dispatch on a chart. */
export type ChartAction =
  | { type: 'dataZoom'; dataZoomIndex?: number; startValue: number; endValue: number }
  | { type: 'dataZoom'; dataZoomIndex?: number; start: number; end: number }
  | { type: 'hideTip' };

export interface ChartApi {
  dispatchAction: (action: ChartAction) => void;
}
