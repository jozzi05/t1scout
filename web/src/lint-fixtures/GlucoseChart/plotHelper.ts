// ESLint fixtures only. Never imported. Linted with the chart folder's rules.

// A type import of uPlot is allowed anywhere in the chart folder.
import type { Options } from 'uplot';
// eslint-disable-next-line @typescript-eslint/no-restricted-imports -- fixture: runtime uPlot import outside the lazy modules
import uPlot from 'uplot';

export const fixtureOptions: Partial<Options> = {};
export const fixturePlot = typeof uPlot;
