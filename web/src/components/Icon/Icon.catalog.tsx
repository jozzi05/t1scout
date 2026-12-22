import type { CatalogEntry } from '../../catalog/entry';
import { Icon } from './Icon';

export default {
  name: 'Icon',
  states: [
    { id: 'default', render: () => <Icon name="info" data-testid="icon" /> },
    { id: 'extra-small', render: () => <Icon name="info" size="xs" data-testid="icon" /> },
  ],
} satisfies CatalogEntry;
