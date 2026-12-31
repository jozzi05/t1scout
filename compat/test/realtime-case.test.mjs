import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createClient, runRealtimeCase } from '../lib/runner.mjs';
import { fakeSocket, storage } from './fake-socket.mjs';

const c = { id: 'rt-storage-003', socket: storage };

test('runRealtimeCase records REST body, ack, and create payload', async (t) => {
  const order = [];
  const { url, namespace } = await fakeSocket(t, (req, res) => {
    order.push(req.method);
    if (req.method === 'DELETE') return res.end('{}');
    namespace.emit('create', { colName: 'entries', doc: { identifier: 'synthetic', srvModified: 1 } });
    res.writeHead(201, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ identifier: 'synthetic', lastModified: 1 }));
  });
  namespace.on('connection', (peer) => {
    peer.on('subscribe', (_payload, ack) => {
      order.push('subscribe');
      ack({ success: true });
    });
  });
  const result = await runRealtimeCase(createClient(url), {
    ...c, request: { method: 'POST', path: '/api/v3/entries', body: { identifier: 'synthetic' } },
    expect: { status: 201, events: [{ name: 'create' }] },
  }, url);
  assert.deepEqual(order, ['DELETE', 'subscribe', 'POST'], 'only entries is reset');
  assert.deepEqual(result, {
    problems: [],
    response: {
      status: 201, headers: { 'content-type': 'application/json' },
      body: { identifier: 'synthetic', lastModified: '<server-time>' }, ack: { success: true },
      events: [{ name: 'create', payload: { colName: 'entries', doc: { identifier: 'synthetic', srvModified: '<server-time>' } } }],
    },
  });
});

test('socket-only cases report wrong names and extras buffered before the ack', async (t) => {
  const { url, namespace } = await fakeSocket(t);
  namespace.on('connection', (peer) => {
    peer.on('subscribe', (_payload, ack) => {
      peer.emit('update', {});
      peer.emit('delete', {});
      ack({ success: true });
    });
  });
  const { problems } = await runRealtimeCase(createClient(url), { ...c, expect: { events: [{ name: 'create' }] } }, url);
  assert.deepEqual(problems, ['expected 1 events, got 2', 'expected event create at index 0']);
});
