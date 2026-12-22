import { io } from 'socket.io-client';

/** Bound one socket operation. Never forward a server-supplied error or packet into the report. */
export async function waitFor(operation, timeoutMs, id, description, socket) {
  const signal = AbortSignal.timeout(timeoutMs);
  const { promise, reject } = Promise.withResolvers();
  const timeout = () => reject(new Error(`${id}: timed out after ${timeoutMs}ms waiting for ${description()}`));
  const disconnected = () => reject(new Error(`${id}: disconnected waiting for ${description()}`));
  signal.addEventListener('abort', timeout);
  socket.on('disconnect', disconnected);
  try {
    return await Promise.race([operation, promise]);
  } finally {
    socket.off('disconnect', disconnected);
    signal.removeEventListener('abort', timeout);
  }
}

/** Listen before connecting: even a push in the same polling response as an ack must count. */
export function collectEvents(expected) {
  const events = [];
  const { promise, resolve } = Promise.withResolvers();
  return {
    receive(name, payload = null) {
      events.push({ name, payload });
      if (events.length >= expected.length) resolve();
    },
    async wait(socket, timeoutMs, id) {
      if (events.length < expected.length) {
        if (!socket.connected) throw new Error(`${id}: disconnected before expected events arrived`);
        await waitFor(promise, timeoutMs, id,
          () => `event ${expected[events.length]?.name} (got ${events.length} events)`, socket);
      }
      // Keep extras already buffered during the REST act; don't wait for a quiet period.
      return events.slice();
    },
  };
}

export async function connectNamespace(baseUrl, { namespace, timeoutMs = 5000, subscribe }, id, collector) {
  const socket = io(new URL(namespace, baseUrl).href, {
    path: '/socket.io/', transports: ['polling'], reconnection: false, forceNew: true, autoConnect: false, timeout: false,
  });
  socket.onAny(collector.receive);
  try {
    const connected = new Promise((resolve, reject) => {
      socket.once('connect', resolve);
      socket.once('connect_error', () => reject(new Error(`${id}: could not connect to ${namespace}`)));
      socket.connect();
    });
    await waitFor(connected, timeoutMs, id, () => `connection to ${namespace}`, socket);
    let ack = null;
    if (subscribe) {
      const reply = new Promise((resolve) => socket.emit(subscribe.event, subscribe.payload, resolve));
      ack = await waitFor(reply, timeoutMs, id, () => 'subscribe ack', socket) ?? null;
    }
    return { socket, ack };
  } catch (error) {
    socket.disconnect();
    throw error;
  }
}
