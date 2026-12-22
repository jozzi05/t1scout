import { test } from 'node:test';
import assert from 'node:assert/strict';
import { collectEvents, connectNamespace } from '../lib/socket.mjs';
import { fakeSocket, storage } from './fake-socket.mjs';

const id = 'rt-storage-003';

test('connectNamespace receives a subscribe ack from the fake server', async (t) => {
  const { url, namespace } = await fakeSocket(t);
  namespace.on('connection', (peer) => {
    peer.on('subscribe', ({ collections }, ack) => ack({ success: true, collections }));
  });
  const { socket, ack } = await connectNamespace(url, storage, id, collectEvents([]));
  t.after(() => socket.disconnect());
  assert.equal(socket.io.engine.transport.name, 'polling');
  assert.equal(socket.io.reconnection(), false);
  assert.deepEqual(ack, { success: true, collections: ['entries'] });
});

test('waitFor rejects with a timeout message when the event never arrives', async (t) => {
  const { url } = await fakeSocket(t);
  const collector = collectEvents([{ name: 'create' }]);
  const { socket } = await connectNamespace(url, { namespace: '/storage' }, id, collector);
  t.after(() => socket.disconnect());
  await assert.rejects(collector.wait(socket, 20, id), {
    message: `${id}: timed out after 20ms waiting for event create (got 0 events)`,
  });
  assert.equal(socket.listeners('disconnect').length, 0);
});

test('collectEvents records arrival order and stops at the expected count', async (t) => {
  const { url, namespace } = await fakeSocket(t);
  const collector = collectEvents([{ name: 'create' }, { name: 'update' }]);
  const { socket } = await connectNamespace(url, { namespace: '/storage' }, id, collector);
  t.after(() => socket.disconnect());
  const events = collector.wait(socket, 3000, id);
  namespace.emit('create', 1);
  namespace.emit('update', 2);
  const captured = await events;
  collector.receive('later', 3);
  assert.deepEqual(captured, [{ name: 'create', payload: 1 }, { name: 'update', payload: 2 }]);
});
