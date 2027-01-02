import type { CatalogEntry } from '../../entry';
import { SettingsScreen } from './SettingsScreen';

export default {
  name: 'SettingsScreen',
  states: [{ id: 'default', fullPage: true, render: () => <SettingsScreen /> }],
} satisfies CatalogEntry;
