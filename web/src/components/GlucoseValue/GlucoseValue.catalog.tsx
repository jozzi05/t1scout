import type { CatalogEntry } from '../../catalog/entry';
import { GlucoseValue } from './GlucoseValue';

export default {
  name: 'GlucoseValue',
  states: [
    { id: 'urgent-low-mgdl', render: () => <GlucoseValue mgdl={48} unit="mg/dL" /> },
    { id: 'low-mgdl', render: () => <GlucoseValue mgdl={68} unit="mg/dL" /> },
    { id: 'in-range-mgdl', render: () => <GlucoseValue mgdl={112} unit="mg/dL" /> },
    { id: 'high-mgdl', render: () => <GlucoseValue mgdl={210} unit="mg/dL" /> },
    { id: 'urgent-high-mgdl', render: () => <GlucoseValue mgdl={295} unit="mg/dL" /> },
    { id: 'urgent-low-mmol', render: () => <GlucoseValue mgdl={48} unit="mmol/L" /> },
    { id: 'low-mmol', render: () => <GlucoseValue mgdl={68} unit="mmol/L" /> },
    { id: 'in-range-mmol', render: () => <GlucoseValue mgdl={112} unit="mmol/L" /> },
    { id: 'high-mmol', render: () => <GlucoseValue mgdl={210} unit="mmol/L" /> },
    { id: 'urgent-high-mmol', render: () => <GlucoseValue mgdl={295} unit="mmol/L" /> },
    { id: 'stale', render: () => <GlucoseValue mgdl={112} unit="mg/dL" isStale /> },
    { id: 'no-reading', render: () => <GlucoseValue mgdl={null} unit="mg/dL" /> },
    { id: 'below-range', render: () => <GlucoseValue mgdl={39} unit="mg/dL" /> },
    { id: 'above-range', render: () => <GlucoseValue mgdl={401} unit="mg/dL" /> },
    { id: 'sensor-error', render: () => <GlucoseValue mgdl={12} unit="mg/dL" /> },
    { id: 'meter-low', render: () => <GlucoseValue mgdl={30} unit="mg/dL" source="meter" /> },
    { id: 'size-lg', render: () => <GlucoseValue mgdl={112} unit="mmol/L" size="lg" /> },
  ],
} satisfies CatalogEntry;
