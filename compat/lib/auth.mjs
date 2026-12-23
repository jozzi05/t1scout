// API v2 auth bootstrap for realtime cases (docs/api/auth.md): a throwaway subject, its access token and a JWT.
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

/**
 * The case's socket options and request with the credentials filled in. The case object is not changed.
 * The subscribe payload gets `accessToken` (auth-ws-010); `Bearer ${jwt}` headers get the JWT, and the
 * api-secret header is left off because API v3 reads only `Authorization` (auth-v3-002).
 */
export function withCredentials(c, { accessToken, jwt }) {
  const { subscribe } = c.socket;
  const socket = subscribe
    ? { ...c.socket, subscribe: { ...subscribe, payload: { ...subscribe.payload, accessToken } } }
    : c.socket;
  if (!c.request) return { socket, request: c.request };
  const headers = Object.fromEntries(Object.entries(c.request.headers ?? {})
    .map(([k, v]) => [k, v === 'Bearer ${jwt}' ? `Bearer ${jwt}` : v]));
  return { socket, request: { ...c.request, headers, auth: false } };
}
