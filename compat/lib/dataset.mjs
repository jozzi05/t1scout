// Seeded Nightscout storage dataset for migration tests. Every value is synthetic.
// Ordinary CGM readings come from generate(); edge-case documents cover the migration spec.

import { DEFAULT_START, generate } from './generate.mjs';

export const DATASET_SEED = 202;
export const COLLECTIONS = [
  'entries', 'treatments', 'devicestatus', 'profile', 'food', 'activity', 'settings',
  'auth_roles', 'auth_subjects',
];
export const DATA_COLLECTIONS = COLLECTIONS.slice(0, 7);

const KIND = {
  entries: 'e1', treatments: 'e2', devicestatus: 'e3', profile: 'e4',
  food: 'e5', activity: 'e6', settings: 'e7', auth_roles: 'e8', auth_subjects: 'e9',
};

const iso = (ms) => new Date(ms).toISOString();
const oid = (hex) => ({ $oid: hex });

/** 24-hex reserved for edge-case ObjectIds: `aa` + collection + seed + index. Never collides with idFor(). */
export function edgeHex(collection, seed, index) {
  return `aa${KIND[collection]}${(seed >>> 0).toString(16).padStart(8, '0')}${index.toString(16).padStart(12, '0')}`;
}

export const idString = (id) => (id && typeof id === 'object' && typeof id.$oid === 'string' ? id.$oid : String(id));
export const isOid = (id) => Boolean(id && typeof id === 'object' && typeof id.$oid === 'string');

function asOidDocs(docs) {
  return docs.map((d) => ({ ...d, _id: oid(d._id) }));
}

function stamp(doc, ms) {
  return { ...doc, srvModified: ms, srvCreated: ms };
}

function profileStore(units, extras) {
  return {
    synthetic: {
      dia: 3,
      timezone: 'UTC',
      units,
      ...extras,
    },
  };
}

/**
 * @param {{seed?: number}} opts
 * @returns {Record<string, object[]>} Nightscout storage collections
 */
export function generateDataset({ seed = DATASET_SEED } = {}) {
  const ordinary = generate({ seed, readings: 24 });
  const t0 = DEFAULT_START;
  const hex = (collection, n) => edgeHex(collection, seed, n);

  const entries = asOidDocs(ordinary.entries).map((e, i) => {
    if (i === 0) return stamp({ ...e, identifier: '00000000-0000-4000-8000-00000000e001' }, t0 + 1);
    if (i === 1) return { ...e }; // no identifier, no server dates
    if (i === 2) return stamp(e, t0 + 2);
    return e;
  });

  const dualHex = hex('entries', 90);
  entries.push(
    stamp({
      _id: hex('entries', 1), type: 'sgv', sgv: 111, date: String(t0 + 3_600_000),
      dateString: iso(t0 + 3_600_000), device: 'synthetic-cgm', identifier: '00000000-0000-4000-8000-00000000e010',
    }, t0 + 10),
    {
      _id: hex('entries', 2), type: 'sgv', sgv: 112, date: t0 + 3_700_000,
      dateString: iso(t0 + 3_700_000), device: 'synthetic-cgm',
      unknownField: 'synthetic-unknown', nested: { flag: true }, tags: ['synthetic-a', 'synthetic-b'], missing: null,
    },
    stamp({
      _id: hex('entries', 3), type: 'mbg', mbg: 120, date: t0 + 3_800_000,
      dateString: iso(t0 + 3_800_000), device: 'synthetic-meter',
      subject: 'synthetic-admin', modifiedBy: 'synthetic-phone',
    }, t0 + 11),
    {
      _id: hex('entries', 4), type: 'cal', date: t0 + 3_900_000, dateString: iso(t0 + 3_900_000),
      device: 'synthetic-cgm', slope: 1000, intercept: 1, scale: 1, isValid: false,
      identifier: '00000000-0000-4000-8000-00000000e011',
    },
    stamp({
      _id: oid(dualHex), type: 'sgv', sgv: 113, date: t0 + 4_000_000,
      dateString: iso(t0 + 4_000_000), device: 'synthetic-cgm',
    }, t0 + 12),
    {
      _id: dualHex, type: 'sgv', sgv: 114, date: t0 + 4_000_001,
      dateString: iso(t0 + 4_000_001), device: 'synthetic-cgm',
    },
    {
      _id: hex('entries', 5), type: 'sgv', sgv: 115, date: t0 + 4_100_000,
      dateString: iso(t0 + 4_100_000), device: 'synthetic-cgm',
    },
  );

  const treatments = asOidDocs(ordinary.treatments).map((t, i) => (
    i === 0 ? stamp({ ...t, identifier: '00000000-0000-4000-8000-00000000t001' }, t0 + 20) : { ...t }
  ));
  treatments.push(
    stamp({
      _id: oid(hex('treatments', 1)), created_at: iso(t0 + 5_000_000), eventType: 'Meal Bolus',
      carbs: '20', insulin: '1.5', enteredBy: 'synthetic', identifier: '00000000-0000-4000-8000-00000000t010',
    }, t0 + 21),
    {
      _id: oid(hex('treatments', 2)), created_at: iso(t0 + 5_100_000), eventType: 'Announcement',
      enteredBy: 'synthetic', notes: '<b>synthetic note</b>',
    },
    stamp({
      _id: oid(hex('treatments', 3)), created_at: iso(t0 + 5_200_000), eventType: 'BG Check',
      glucose: 5.6, glucoseType: 'Finger', units: 'mmol', enteredBy: 'synthetic',
      subject: 'synthetic-phone', modifiedBy: 'synthetic-admin',
    }, t0 + 22),
    {
      _id: oid(hex('treatments', 4)), created_at: iso(t0 + 5_300_000), eventType: 'Correction Bolus',
      insulin: 0.8, enteredBy: 'synthetic',
      syncIdentifier: 'synthetic-sync-1', uuid: '00000000-0000-4000-8000-00000000t011',
      NSCLIENT_ID: 'synthetic-nsclient-1', pumpId: 1, pumpSerial: 'synthetic-pump', pumpType: 'synthetic-pump-type',
    },
    {
      _id: hex('treatments', 5).toUpperCase(), created_at: iso(t0 + 5_400_000), eventType: 'Note',
      enteredBy: 'synthetic', notes: 'synthetic uppercase id',
    },
    stamp({
      _id: 'treatment-not-hex-1', created_at: iso(t0 + 5_500_000), eventType: 'Note',
      enteredBy: 'synthetic', notes: 'synthetic non-hex id',
    }, t0 + 23),
    {
      _id: oid(hex('treatments', 6)), created_at: iso(t0 + 5_600_000), eventType: 'Meal Bolus',
      carbs: 30, insulin: 2, enteredBy: 'synthetic', isValid: false,
    },
    {
      _id: oid(hex('treatments', 7)), created_at: iso(t0 + 5_700_000), eventType: 'Temp Basal',
      rate: 0.5, duration: 30, enteredBy: 'synthetic',
      unknownField: 'synthetic-unknown', nested: { pump: { mode: 'synthetic' } }, tags: ['synthetic'], extra: null,
    },
  );

  const devicestatus = asOidDocs(ordinary.devicestatus).map((d, i) => (
    i === 0 ? stamp({ ...d, identifier: '00000000-0000-4000-8000-00000000d001' }, t0 + 30) : { ...d }
  ));
  devicestatus.push(
    stamp({
      _id: oid(hex('devicestatus', 1)), device: 'synthetic-uploader', created_at: iso(t0 + 6_000_000),
      identifier: '00000000-0000-4000-8000-00000000d010',
      uploader: { battery: 80 }, pump: { reservoir: 120, battery: { percent: 70 } },
      openaps: { iob: { iob: 0.4, timestamp: iso(t0 + 6_000_000) } },
      loop: { name: 'synthetic-loop', timestamp: iso(t0 + 6_000_000) },
    }, t0 + 31),
    {
      _id: hex('devicestatus', 2), device: 'synthetic-uploader', created_at: iso(t0 + 6_100_000),
      uploader: { battery: 75 },
    },
    {
      _id: oid(hex('devicestatus', 3)), device: 'synthetic-uploader', created_at: iso(t0 + 6_200_000),
      isValid: false, uploader: { battery: 10 },
    },
    stamp({
      _id: oid(hex('devicestatus', 4)), device: 'synthetic-uploader', created_at: iso(t0 + 6_300_000),
      subject: 'synthetic-admin', modifiedBy: 'synthetic-phone',
      uploader: { battery: 60 }, unknownField: true, nested: { ok: 1 }, tags: [1, 2], extra: null,
    }, t0 + 32),
  );

  const profile = [
    stamp({
      _id: oid(hex('profile', 1)), defaultProfile: 'synthetic', startDate: iso(t0), created_at: iso(t0),
      mills: t0, identifier: '00000000-0000-4000-8000-00000000p001',
      store: profileStore('mg/dl', {
        basal: [{ time: '00:00', value: 0.8, timeAsSeconds: 0 }],
        target_low: [{ time: '00:00', value: 80, timeAsSeconds: 0 }],
        target_high: [{ time: '00:00', value: 180, timeAsSeconds: 0 }],
      }),
    }, t0 + 40),
    {
      _id: oid(hex('profile', 2)), defaultProfile: 'synthetic', startDate: iso(t0 + 86_400_000),
      created_at: iso(t0 + 86_400_000), mills: t0 + 86_400_000,
      store: profileStore('mmol', {
        basal: [{ time: '00:00', value: 0.7, timeAsSeconds: 0 }],
        target_low: [{ time: '00:00', value: 4.4, timeAsSeconds: 0 }],
        target_high: [{ time: '00:00', value: 10, timeAsSeconds: 0 }],
      }),
    },
    stamp({
      _id: oid(hex('profile', 3)), defaultProfile: 'synthetic', startDate: iso(t0 + 172_800_000),
      created_at: iso(t0 + 172_800_000), mills: t0 + 172_800_000, isValid: false,
      identifier: '00000000-0000-4000-8000-00000000p002',
      store: profileStore('mg/dl', { basal: [{ time: '00:00', value: 0.6, timeAsSeconds: 0 }] }),
    }, t0 + 41),
  ];

  const food = [
    stamp({
      _id: oid(hex('food', 1)), type: 'food', name: 'synthetic-apple', carbs: 15, portion: 1,
      hidden: 'false', hideafteruse: 'true', position: '1',
      identifier: '00000000-0000-4000-8000-00000000f001', created_at: iso(t0),
    }, t0 + 50),
    {
      _id: oid(hex('food', 2)), type: 'quickpick', name: 'synthetic-quick', carbs: 20,
      hidden: false, hideafteruse: true, position: 2, created_at: iso(t0 + 1000),
    },
    stamp({
      _id: hex('food', 3), type: 'food', name: 'synthetic-rice', carbs: 40,
      hidden: 'true', hideafteruse: 'false', position: '3', created_at: iso(t0 + 2000),
    }, t0 + 51),
    {
      _id: oid(hex('food', 4)), type: 'quickpick', name: 'synthetic-hidden', carbs: 10,
      hidden: true, hideafteruse: false, position: 4, created_at: iso(t0 + 3000), isValid: false,
      identifier: '00000000-0000-4000-8000-00000000f002',
    },
    {
      _id: oid(hex('food', 5)), type: 'food', name: 'synthetic-nulls', carbs: 5,
      hidden: 'false', position: '5', created_at: iso(t0 + 4000),
      unknownField: 'synthetic-unknown', nested: { group: 'synthetic' }, tags: ['food'], extra: null,
    },
    stamp({
      _id: oid(hex('food', 6)), type: 'food', name: 'synthetic-subject', carbs: 8,
      hidden: false, position: 6, created_at: iso(t0 + 5000),
      subject: 'synthetic-phone', modifiedBy: 'synthetic-admin',
    }, t0 + 52),
    {
      _id: oid(hex('food', 7)), type: 'food', name: 'synthetic-nan-gi', gi: 'NaN',
      carbs: 12, created_at: iso(t0 + 6000),
    },
    {
      _id: oid(hex('food', 8)), type: 'quickpick', name: 'synthetic-no-position',
      position: '99999', carbs: 9, created_at: iso(t0 + 7000),
    },
  ];

  const activity = [
    {
      _id: oid(hex('activity', 1)), created_at: iso(t0), type: 'heartrate', heartrate: 70,
      identifier: '00000000-0000-4000-8000-00000000a001', enteredBy: 'synthetic',
    },
    {
      _id: oid(hex('activity', 2)), created_at: iso(t0 + 60_000), type: 'steps', steps: 12,
      enteredBy: 'synthetic',
    },
    {
      _id: hex('activity', 3), created_at: iso(t0 + 120_000), type: 'motion',
      identifier: '00000000-0000-4000-8000-00000000a002', enteredBy: 'synthetic', isValid: false,
    },
    {
      _id: oid(hex('activity', 4)), created_at: iso(t0 + 180_000), type: 'heartrate', heartrate: 72,
      enteredBy: 'synthetic', subject: 'synthetic-admin', modifiedBy: 'synthetic-phone',
      unknownField: 'synthetic-unknown', nested: { src: 'synthetic' }, tags: ['activity'], extra: null,
    },
  ];

  const settings = [
    stamp({
      _id: oid(hex('settings', 1)), identifier: 'aaps', app: 'AAPS', date: t0,
      ntp: { synced: true }, pump: { name: 'synthetic-pump' },
      unsanitised: '<i>synthetic aaps</i>',
    }, t0 + 60),
    stamp({
      _id: oid(hex('settings', 2)), identifier: 'aaps-state', app: 'AAPS', date: t0 + 1000,
      state: 'synthetic-state', markup: '<b>synthetic state</b>',
    }, t0 + 61),
    {
      _id: oid(hex('settings', 3)), app: 'synthetic-app', date: t0 + 2000,
      isValid: false,
    },
  ];

  const auth_roles = [
    {
      _id: oid(hex('auth_roles', 1)), name: 'readable', permissions: ['*:*:read'],
      notes: 'synthetic stored readable', created_at: iso(t0),
    },
    {
      _id: oid(hex('auth_roles', 2)), name: 'aaps-client',
      permissions: ['*:*:read', 'api:treatments:create', 'api:devicestatus:create'],
      notes: 'synthetic aaps-client', created_at: iso(t0 + 1),
    },
    {
      _id: oid(hex('auth_roles', 3)), name: 'legacy-careportal', permissions: ['api:treatments:create'],
      notes: 'synthetic legacy-careportal', created_at: iso(t0 + 2),
    },
    {
      _id: oid(hex('auth_roles', 4)), name: 'synthetic-pebble', permissions: ['api:pebble:read'],
      notes: 'synthetic no-grant permission', created_at: iso(t0 + 3),
    },
  ];

  const auth_subjects = [
    {
      _id: oid(hex('auth_subjects', 1)), name: 'synthetic-admin', roles: ['admin'],
      notes: 'synthetic admin subject', created_at: iso(t0),
    },
    {
      _id: oid(hex('auth_subjects', 2)), name: 'synthetic-phone', roles: ['aaps-client'],
      notes: 'synthetic stored-role subject', created_at: iso(t0 + 1),
    },
    {
      _id: oid(hex('auth_subjects', 3)), name: 'synthetic-missing', roles: ['role-that-does-not-exist'],
      notes: 'synthetic missing-role subject', created_at: iso(t0 + 2),
    },
    {
      _id: oid(hex('auth_subjects', 4)), name: 'synthetic-stale', roles: ['readable'],
      notes: 'synthetic leftover token fields', created_at: iso(t0 + 3),
      accessToken: 'synthetic-stale-access-token',
      accessTokenDigest: 'synthetic-stale-digest',
      digest: 'synthetic-stale-digest-value',
    },
  ];

  return { entries, treatments, devicestatus, profile, food, activity, settings, auth_roles, auth_subjects };
}

/** Hex used for the ObjectId+string pair in entries (seed-dependent). */
export function dualIdHex(seed = DATASET_SEED) {
  return edgeHex('entries', seed, 90);
}
