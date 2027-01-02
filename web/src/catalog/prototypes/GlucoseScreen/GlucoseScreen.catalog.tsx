import type { CatalogEntry } from '../../entry';
import { GlucoseScreen } from './GlucoseScreen';

export default {
  name: 'GlucoseScreen',
  states: [
    { id: 'default', fullPage: true, render: () => <GlucoseScreen /> },
    {
      id: 'urgent-low',
      fullPage: true,
      render: () => <GlucoseScreen scenario="urgent-low" unit="mmol/L" />,
    },
    { id: 'stale', fullPage: true, render: () => <GlucoseScreen scenario="stale" /> },
    { id: 'no-data', fullPage: true, render: () => <GlucoseScreen scenario="no-data" /> },
  ],
} satisfies CatalogEntry;
