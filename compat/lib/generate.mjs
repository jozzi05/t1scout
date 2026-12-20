// Seeded, deterministic generator of synthetic Nightscout data. Nothing here comes from a real person:
// glucose follows a sine-shaped rate of change plus seeded noise, so every trend arrow appears.

export const DEFAULT_START = Date.UTC(2026, 0, 15, 0, 0, 0); // 2026-01-15T00:00:00.000Z
const FIVE_MIN = 5 * 60 * 1000;

// Nightscout/xDrip arrows by rate of change in mg/dL per minute (upper bound exclusive).
const ARROWS = [
  [-3.5, 'DoubleDown'], [-2, 'SingleDown'], [-1, 'FortyFiveDown'], [1, 'Flat'],
  [2, 'FortyFiveUp'], [3.5, 'SingleUp'], [Infinity, 'DoubleUp'],
];
export const directionFor = (ratePerMin) => ARROWS.find(([max]) => ratePerMin < max)[1];

// mulberry32: tiny, fast, good enough for test data, identical on every platform.
export function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// Deterministic 24-hex ObjectId-shaped ids: <collection code 2><seed 8><index 14>.
const CODES = { entries: 'e1', treatments: 'e2', devicestatus: 'e3' };
export const idFor = (collection, seed, index) =>
  CODES[collection] + (seed >>> 0).toString(16).padStart(8, '0') + index.toString(16).padStart(14, '0');

const iso = (ms) => new Date(ms).toISOString();
const round1 = (x) => Math.round(x * 10) / 10;

/**
 * @param {{seed?: number, readings?: number, start?: number}} opts
 *   readings: number of 5-minute CGM readings; mbg every 6 h, one cal at the start,
 *   treatments every 2 h, devicestatus every 30 min.
 */
export function generate({ seed = 1, readings = 288, start = DEFAULT_START } = {}) {
  const rand = rng(seed);
  const entries = [];
  const treatments = [];
  const devicestatus = [];
  let sgv = 70 + Math.round(rand() * 30); // the first upswing adds ~260 mg/dL
  let iob = 0;

  entries.push({
    _id: idFor('entries', seed, 0), type: 'cal', device: 'synthetic-cgm', date: start,
    dateString: iso(start), slope: 1000, intercept: round1(rand() * 2000), scale: 1,
  });

  for (let i = 0; i < readings; i++) {
    const date = start + i * FIVE_MIN;
    // Full sweep from DoubleUp to DoubleDown every 3 hours (36 readings), plus noise.
    const rate = 4.5 * Math.sin((2 * Math.PI * i) / 36) + (rand() - 0.5);
    const next = Math.min(400, Math.max(40, Math.round(sgv + rate * 5)));
    const delta = i === 0 ? 0 : next - sgv;
    sgv = next;
    entries.push({
      _id: idFor('entries', seed, entries.length), type: 'sgv', sgv, delta,
      direction: i === 0 ? 'NONE' : directionFor(delta / 5), noise: 1,
      device: 'synthetic-cgm', date, dateString: iso(date),
    });
    if (i % 72 === 36) {
      entries.push({
        _id: idFor('entries', seed, entries.length), type: 'mbg', device: 'synthetic-meter',
        mbg: sgv + Math.round((rand() - 0.5) * 20), date: date + 1000, dateString: iso(date + 1000),
      });
    }
    if (i % 24 === 12) {
      const meal = (i / 24) % 2 < 1;
      const carbs = meal ? 20 + Math.round(rand() * 40) : null;
      const insulin = round1(meal ? carbs / 10 : 0.5 + rand() * 2);
      treatments.push({
        _id: idFor('treatments', seed, treatments.length), created_at: iso(date),
        eventType: meal ? 'Meal Bolus' : 'Correction Bolus', carbs, insulin, enteredBy: 'synthetic',
      });
      treatments.push({
        _id: idFor('treatments', seed, treatments.length), created_at: iso(date + FIVE_MIN),
        eventType: 'Temp Basal', rate: round1(rand() * 2), duration: 30, enteredBy: 'synthetic',
      });
      iob += insulin;
    }
    if (i % 6 === 0) {
      iob = round1(iob * 0.9);
      devicestatus.push({
        _id: idFor('devicestatus', seed, devicestatus.length), device: 'synthetic-uploader', created_at: iso(date),
        uploader: { battery: 100 - (Math.floor(i / 6) % 80) },
        pump: { reservoir: round1(200 - i * 0.1), battery: { percent: 90 } },
        openaps: { iob: { iob, timestamp: iso(date) } },
      });
    }
  }
  return { entries, treatments, devicestatus };
}
