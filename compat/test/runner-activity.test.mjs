import { test } from 'node:test';
import assert from 'node:assert/strict';
import { prepare, runCase, touchedCollections, touchesActivity } from '../lib/runner.mjs';

const ACTIVITY_LIST =
  '/api/v1/activity.json?find[created_at][$gte]=1970-01-01T00:00:00.000Z&count=100000';
const RESET = [
  '/api/v1/entries/*?find[date][$gte]=0',
  '/api/v1/treatments/*?find[created_at][$gte]=1970',
  '/api/v1/devicestatus/*?find[created_at][$gte]=1970',
];
const LEFTOVER = '65a4f00000000000000000b1';
const SETUP_ID = '65A4F00000000000000000A1';
const SECRET_BODY = { leaked: 'do-not-put-this-in-the-error' };

const jsonHeaders = { get: (name) => (name === 'content-type' ? 'application/json' : null) };

function activityCase(overrides = {}) {
  return {
    id: 'v1-activity-001',
    title: 'Reporter window',
    spec: 'docs/api/v1/activity.md',
    setup: {
      activity: [{
        _id: SETUP_ID,
        type: 'hr-bpm',
        created_at: '2026-01-15T08:00:00.000Z',
        bpm: 70,
        enteredBy: 'synthetic-tester',
      }],
    },
    request: {
      method: 'GET',
      path: '/api/v1/activity.json?find[created_at][$gte]=2026-01-15T00:00:00.000Z&count=100000',
    },
    expect: { status: 200 },
    t1scout: { pending: true },
    ...overrides,
  };
}

function fakeRequest(handler) {
  const calls = [];
  const request = async (req) => {
    calls.push({ method: req.method, path: req.path, body: req.body });
    return handler(req, calls);
  };
  request.calls = calls;
  return request;
}

function ok(body = []) {
  return { status: 200, headers: jsonHeaders, body };
}

test('touchesActivity is true for setup.activity and activity paths, including an empty setup array', () => {
  assert.equal(touchesActivity({ setup: { activity: [] } }), true);
  assert.equal(touchesActivity({ setup: { activity: [{ bpm: 70 }] } }), true);
  assert.equal(touchesActivity({ request: { path: '/api/v1/activity' } }), true);
  assert.equal(touchesActivity({ request: { path: '/api/v1/activity.json?count=1' } }), true);
  assert.equal(touchesActivity({ request: { path: '/api/v1/activity/65a4f00000000000000000a1' } }), true);
  assert.equal(touchesActivity({ request: { path: '/api/v1/entries.json' } }), false);
  assert.equal(touchesActivity({ id: 'rt-storage-010', socket: { namespace: '/storage' } }), false);
});

test('runCase for an activity case resets activity, seeds setup, then issues the request', async () => {
  let lists = 0;
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE' && RESET.includes(req.path)) return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) {
      lists += 1;
      return ok(lists === 1 ? [{ _id: LEFTOVER }] : []);
    }
    if (req.method === 'DELETE' && req.path === `/api/v1/activity/${LEFTOVER}`) return ok({});
    if (req.method === 'POST' && req.path === '/api/v1/activity') return ok(req.body);
    if (req.method === 'GET' && req.path.startsWith('/api/v1/activity.json?find[created_at]')) {
      return ok([]);
    }
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  const c = activityCase();
  const knownIds = await prepare(fakeRequest((req) => {
    if (req.method === 'DELETE' && RESET.includes(req.path)) return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) return ok([]);
    if (req.method === 'POST' && req.path === '/api/v1/activity') return ok(req.body);
    throw new Error(`unexpected ${req.method} ${req.path}`);
  }), c);
  assert.equal(knownIds.has(SETUP_ID.toLowerCase()), true);

  await runCase(request, c);
  assert.deepEqual(request.calls.map(({ method, path }) => `${method} ${path}`), [
    `GET ${ACTIVITY_LIST}`,
    `DELETE /api/v1/activity/${LEFTOVER}`,
    `GET ${ACTIVITY_LIST}`,
    'POST /api/v1/activity',
    `GET ${c.request.path}`,
  ]);
});

test('an entries-only case makes no /api/v1/activity call', async () => {
  const request = fakeRequest((req) => {
    if (req.path.startsWith('/api/v1/activity')) throw new Error(`activity call ${req.path}`);
    if (req.method === 'DELETE') return ok({});
    return ok([]);
  });
  await runCase(request, {
    id: 'v1-entries-001',
    request: { method: 'GET', path: '/api/v1/entries.json' },
    expect: { status: 200 },
  });
  assert.equal(request.calls.some((c) => c.path.startsWith('/api/v1/activity')), false);
});

test('an rt case with no request and no setup makes no call', async () => {
  const request = fakeRequest(() => ok({}));
  await prepare(request, { id: 'rt-storage-000', socket: { namespace: '/storage' } });
  assert.deepEqual(request.calls, []);
});

test('touchedCollections follows the request path and the seeded collections', () => {
  assert.deepEqual(touchedCollections({ request: { path: '/api/v1/entries.json?count=1' } }), ['entries']);
  assert.deepEqual(touchedCollections({ request: { path: '/api/v1/entries/sgv' } }), ['entries']);
  assert.deepEqual(touchedCollections({ request: { path: '/api/v3/entries' } }), ['entries']);
  assert.deepEqual(touchedCollections({ request: { path: '/api/v1/treatments' } }), ['treatments']);
  assert.deepEqual(touchedCollections({ request: { path: '/api/v1/entriesx' } }), []);
  assert.deepEqual(touchedCollections({ request: { path: '/api/v1/compat-cors-probe' } }), []);
  assert.deepEqual(touchedCollections(activityCase()), []);
  assert.deepEqual(touchedCollections({
    setup: { devicestatus: [{ created_at: '2026-01-15T08:00:00.000Z' }] },
    request: { path: '/api/v1/entries' },
  }), ['entries', 'devicestatus']);
});

test('an entries-only case resets only entries', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE' && req.path === RESET[0]) return ok({});
    if (req.method === 'GET') return ok([]);
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await runCase(request, {
    id: 'v1-entries-001',
    request: { method: 'GET', path: '/api/v1/entries.json' },
    expect: { status: 200 },
  });
  assert.deepEqual(request.calls.map(({ method, path }) => `${method} ${path}`), [
    `DELETE ${RESET[0]}`,
    'GET /api/v1/entries.json',
  ]);
});

test('a case without collection data resets nothing', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE') throw new Error(`reset ${req.path}`);
    return ok({});
  });
  await runCase(request, {
    id: 'v1-query-004-get',
    request: { method: 'GET', path: '/api/v1/compat-cors-probe' },
    expect: { status: 200 },
  });
  assert.deepEqual(request.calls.map(({ path }) => path), ['/api/v1/compat-cors-probe']);
});

test('activity reset GET non-200 names the path and status and omits the body', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE') return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) {
      return { status: 500, headers: jsonHeaders, body: SECRET_BODY };
    }
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await assert.rejects(() => prepare(request, activityCase()), (err) => {
    assert.match(err.message, new RegExp(`reset ${ACTIVITY_LIST.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')} answered 500`));
    assert.equal(err.message.includes('do-not-put-this-in-the-error'), false);
    return true;
  });
});

test('activity DELETE non-200 names the path and status and omits the body', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE' && RESET.includes(req.path)) return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) return ok([{ _id: LEFTOVER }]);
    if (req.method === 'DELETE' && req.path === `/api/v1/activity/${LEFTOVER}`) {
      return { status: 503, headers: jsonHeaders, body: SECRET_BODY };
    }
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await assert.rejects(() => prepare(request, activityCase()), (err) => {
    assert.equal(err.message, `reset /api/v1/activity/${LEFTOVER} answered 503`);
    assert.equal(err.message.includes('do-not-put-this-in-the-error'), false);
    return true;
  });
});

test('a returned non-24-hex activity _id names the path and omits the body', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE') return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) {
      return ok([{ _id: 'not-a-hex-id', note: 'do-not-put-this-in-the-error' }]);
    }
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await assert.rejects(() => prepare(request, activityCase()), (err) => {
    assert.equal(err.message, `reset ${ACTIVITY_LIST} returned a non-24-hex _id`);
    assert.equal(err.message.includes('do-not-put-this-in-the-error'), false);
    return true;
  });
});

test('a non-empty activity verify GET throws reset activity left N documents', async () => {
  let lists = 0;
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE' && RESET.includes(req.path)) return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) {
      lists += 1;
      return ok(lists === 1 ? [] : [{ _id: LEFTOVER, note: 'do-not-put-this-in-the-error' }]);
    }
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await assert.rejects(() => prepare(request, activityCase()), (err) => {
    assert.equal(err.message, 'reset activity left 1 documents');
    assert.equal(err.message.includes('do-not-put-this-in-the-error'), false);
    return true;
  });
});

test('activity seed POST non-200 names the path and status and omits the body', async () => {
  const request = fakeRequest((req) => {
    if (req.method === 'DELETE') return ok({});
    if (req.method === 'GET' && req.path === ACTIVITY_LIST) return ok([]);
    if (req.method === 'POST' && req.path === '/api/v1/activity') {
      return { status: 400, headers: jsonHeaders, body: SECRET_BODY };
    }
    throw new Error(`unexpected ${req.method} ${req.path}`);
  });
  await assert.rejects(() => prepare(request, activityCase()), (err) => {
    assert.equal(err.message, 'setup /api/v1/activity answered 400');
    assert.equal(err.message.includes('do-not-put-this-in-the-error'), false);
    return true;
  });
});
