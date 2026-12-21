import type { CatalogEntry } from '../../catalog/entry';
import type { Direction } from '../../glucose/direction';
import { TrendArrow } from './TrendArrow';

const TREND_STATES: ReadonlyArray<{ id: string; direction: Direction }> = [
  { id: 'triple-up', direction: 'TripleUp' },
  { id: 'double-up', direction: 'DoubleUp' },
  { id: 'single-up', direction: 'SingleUp' },
  { id: 'forty-five-up', direction: 'FortyFiveUp' },
  { id: 'flat', direction: 'Flat' },
  { id: 'forty-five-down', direction: 'FortyFiveDown' },
  { id: 'single-down', direction: 'SingleDown' },
  { id: 'double-down', direction: 'DoubleDown' },
  { id: 'triple-down', direction: 'TripleDown' },
  { id: 'not-computable', direction: 'NOT COMPUTABLE' },
  { id: 'rate-out-of-range', direction: 'RATE OUT OF RANGE' },
  { id: 'none', direction: 'NONE' },
];

export default {
  name: 'TrendArrow',
  states: TREND_STATES.map(({ id, direction }) => ({
    id,
    render: () => <TrendArrow direction={direction} />,
  })),
} satisfies CatalogEntry;
