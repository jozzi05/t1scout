import type { CatalogEntry } from '../../entry';
import { ThemeSample } from './ThemeSample';

export default {
  name: 'ThemeSample',
  states: [
    { id: 'default', fullPage: true, render: () => <ThemeSample /> },
    { id: 'subtree', fullPage: true, render: () => <ThemeSample withSubtree /> },
  ],
} satisfies CatalogEntry;
