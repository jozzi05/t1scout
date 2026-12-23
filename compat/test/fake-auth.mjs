// A fake Nightscout for realtime cases: v1 reset, the v2 subject/JWT endpoints (docs/api/auth.md) and a hook
// for the case's own request. Values are synthetic.
export const SECRET = 'synthetic-placeholder-secret';
export const ACCESS_TOKEN = 'compatphone-0123456789abcdef';
export const JWT = 'synthetic-jwt-value';
const SUBJECTS = '/api/v2/authorization/subjects';

export function json(res, status, body) {
  res.writeHead(status, { 'content-type': 'application/json' });
  res.end(JSON.stringify(body));
}

/**
 * @param {{act?: Function, subjects?: object[], jwtStatus?: number}} options
 *   `act(req, res, body)` answers everything else; `subjects` are already stored.
 * @returns {{handler: Function, calls: object[], subjects: object[]}}
 */
export function fakeAuth({ act = (_req, res) => json(res, 404, {}), subjects = [], jwtStatus = 200 } = {}) {
  const state = { calls: [], subjects: [...subjects] };
  state.handler = async (req, res) => {
    const { pathname } = new URL(req.url, 'http://fake');
    let body = '';
    for await (const chunk of req) body += chunk;
    state.calls.push({ method: req.method, path: pathname, headers: req.headers, body });
    if (req.method === 'DELETE' && pathname.startsWith('/api/v1/')) return json(res, 200, {});
    if (pathname.startsWith(SUBJECTS) && !req.headers['api-secret']) return json(res, 401, {});
    if (pathname === SUBJECTS && req.method === 'GET') return json(res, 200, state.subjects);
    if (pathname === SUBJECTS && req.method === 'POST') {
      const doc = { ...JSON.parse(body), _id: '65a4f00000000000000000aa' };
      state.subjects.push({ ...doc, accessToken: ACCESS_TOKEN });
      return json(res, 200, doc);
    }
    if (pathname.startsWith(`${SUBJECTS}/`) && req.method === 'DELETE') {
      const id = pathname.slice(SUBJECTS.length + 1);
      state.subjects = state.subjects.filter((s) => s._id !== id);
      return json(res, 200, {});
    }
    if (pathname === `/api/v2/authorization/request/${ACCESS_TOKEN}`) {
      return jwtStatus === 200 ? json(res, 200, { token: JWT }) : json(res, jwtStatus, { status: jwtStatus });
    }
    return act(req, res, body);
  };
  return state;
}
