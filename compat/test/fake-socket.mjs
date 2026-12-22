import { once } from 'node:events';
import { createServer } from 'node:http';
import { Server } from 'socket.io';

export const storage = {
  namespace: '/storage', timeoutMs: 3000,
  subscribe: { event: 'subscribe', payload: { collections: ['entries'] } },
};

export async function fakeSocket(t, handler = (_req, res) => res.end('{}')) {
  const server = createServer(handler);
  const io = new Server(server, { transports: ['polling'] });
  t.after(() => io.close());
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return { url: `http://127.0.0.1:${server.address().port}`, namespace: io.of(storage.namespace) };
}
