import type { CatalogEntry } from '../../entry';
import { ReportScreen } from './ReportScreen';

export default {
  name: 'ReportScreen',
  states: [{ id: 'default', fullPage: true, render: () => <ReportScreen /> }],
} satisfies CatalogEntry;
