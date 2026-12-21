import type { CatalogEntry } from '../../catalog/entry';
import { TimeAgo } from './TimeAgo';

const FIXED_NOW = new Date('2026-12-21T12:00:00.000Z');
const JUST_NOW_DATE = new Date('2026-12-21T11:59:30.000Z');
const MINUTES_AGO_DATE = new Date('2026-12-21T11:55:00.000Z');
const HOURS_AGO_DATE = new Date('2026-12-21T09:00:00.000Z');
const DAYS_AGO_DATE = new Date('2026-12-19T12:00:00.000Z');
const FUTURE_DATE = new Date('2026-12-21T12:03:00.000Z');
const INVALID_DATE = new Date('invalid');

export default {
  name: 'TimeAgo',
  states: [
    { id: 'just-now', render: () => <TimeAgo date={JUST_NOW_DATE} now={FIXED_NOW} /> },
    { id: 'minutes-ago', render: () => <TimeAgo date={MINUTES_AGO_DATE} now={FIXED_NOW} /> },
    { id: 'hours-ago', render: () => <TimeAgo date={HOURS_AGO_DATE} now={FIXED_NOW} /> },
    { id: 'days-ago', render: () => <TimeAgo date={DAYS_AGO_DATE} now={FIXED_NOW} /> },
    { id: 'future', render: () => <TimeAgo date={FUTURE_DATE} now={FIXED_NOW} /> },
    { id: 'invalid-date', render: () => <TimeAgo date={INVALID_DATE} now={FIXED_NOW} /> },
  ],
} satisfies CatalogEntry;
