// API v2 auth bootstrap for realtime and HTTP cases (docs/api/auth.md): a throwaway subject, its access
// token and a JWT.
// The values only go to the socket subscribe and the case request. Errors name the step and status, never a
// response body, a URL with a token in it, or a library error message.
const SUBJECTS = '/api/v2/authorization/subjects';

async function call(request, step, options) {
  try {
    return await request(options);
  } catch {
    throw new Error(`auth: ${step} failed`);
  }
}

async function listSubjects(request) {
  const res = await call(request, 'list subjects', { method: 'GET', path: SUBJECTS });
  if (res.status !== 200 || !Array.isArray(res.body)) throw new Error(`auth: list subjects answered ${res.status}`);
  return res.body;
}

/** Delete every subject named `name` (auth-v2-005), so a case starts and ends without it. */
export async function removeSubject(request, name) {
  for (const s of (await listSubjects(request)).filter((x) => x?.name === name)) {
    const res = await call(request, 'delete subject', {
      method: 'DELETE', path: `${SUBJECTS}/${encodeURIComponent(String(s._id))}`,
    });
    if (res.status !== 200) throw new Error(`auth: delete subject answered ${res.status}`);
  }
}

/**
 * Create `subject` with `roles` through the API secret, read its derived access token from `GET /subjects`
 * (auth-v2-003) and exchange it for a JWT (auth-jwt-001).
 * @returns {Promise<{accessToken: string, jwt: string}>}
 */
export async function bootstrapAuth(request, { subject, roles }) {
  await removeSubject(request, subject);
  const created = await call(request, 'create subject', {
    method: 'POST', path: SUBJECTS, body: { name: subject, roles, notes: 'compat harness, generated' },
  });
  if (created.status !== 200) throw new Error(`auth: create subject answered ${created.status}`);
  const { accessToken } = (await listSubjects(request)).find((x) => x?.name === subject) ?? {};
  if (typeof accessToken !== 'string' || !accessToken) throw new Error('auth: the subject has no access token');
  const res = await call(request, 'request a JWT', {
    method: 'GET', path: `/api/v2/authorization/request/${encodeURIComponent(accessToken)}`, auth: false,
  });
  if (res.status !== 200 || typeof res.body?.token !== 'string' || !res.body.token) {
    throw new Error(`auth: JWT request answered ${res.status}`);
  }
  return { accessToken, jwt: res.body.token };
}

const ACCESS_TOKEN = '${accessToken}';

/** `path` with a `token=${accessToken}` query pair set to the token (the case validation allows no other place). */
function withQueryToken(path, accessToken) {
  const at = path.indexOf('?');
  if (at < 0) return path;
  const pairs = path.slice(at + 1).split('&')
    .map((pair) => (pair === `token=${ACCESS_TOKEN}` ? `token=${encodeURIComponent(accessToken)}` : pair));
  return `${path.slice(0, at)}?${pairs.join('&')}`;
}

/**
 * The case's socket options and request with the credentials filled in. The case object is not changed.
 * The subscribe payload gets `accessToken` (auth-ws-010); `Bearer ${jwt}` headers get the JWT; a whole
 * `${accessToken}` api-secret header or `?token=` value gets the access token. The request is always sent
 * without the harness's own api-secret (`auth: false`): API v3 reads only `Authorization` (auth-v3-002), and a
 * v1 check must see only the case's credential.
 */
export function withCredentials(c, { accessToken, jwt }) {
  const subscribe = c.socket?.subscribe;
  const socket = subscribe
    ? { ...c.socket, subscribe: { ...subscribe, payload: { ...subscribe.payload, accessToken } } }
    : c.socket;
  if (!c.request) return { socket, request: c.request };
  const headers = Object.fromEntries(Object.entries(c.request.headers ?? {}).map(([k, v]) => {
    if (v === 'Bearer ${jwt}') return [k, `Bearer ${jwt}`];
    if (v === ACCESS_TOKEN) return [k, accessToken];
    return [k, v];
  }));
  return { socket, request: { ...c.request, path: withQueryToken(c.request.path, accessToken), headers, auth: false } };
}
