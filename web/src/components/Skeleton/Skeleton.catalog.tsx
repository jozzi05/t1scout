import type { CatalogEntry } from '../../catalog/entry';
import { Skeleton } from './Skeleton';

export default {
  name: 'Skeleton',
  states: [
    { id: 'text', render: () => <Skeleton /> },
    { id: 'text-one-line', render: () => <Skeleton lines={1} /> },
    { id: 'block', render: () => <Skeleton shape="block" /> },
  ],
} satisfies CatalogEntry;
