import type { CatalogEntry } from '../../entry';
import { TreatmentsScreen } from './TreatmentsScreen';

export default {
  name: 'TreatmentsScreen',
  states: [{ id: 'default', fullPage: true, render: () => <TreatmentsScreen /> }],
} satisfies CatalogEntry;
