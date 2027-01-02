/**
 * HTTP error returned by the t1scout API. Only carries the numeric status code;
 * response bodies are never included in `message` or `toString()`.
 */
export class ApiError extends Error {
  readonly status: number;

  constructor(status: number) {
    super(`HTTP ${String(status)}`);
    this.name = 'ApiError';
    this.status = status;
  }
}

export type ApiErrorKey =
  'api.error.network' | 'api.error.unauthorized' | 'api.error.server' | 'api.error.unknown';

/**
 * Maps a failed API call error to a translation key so the UI never displays
 * raw server response bodies.
 */
export function apiErrorKey(error: unknown): ApiErrorKey {
  // `AbortSignal.timeout()` rejects with a `TimeoutError`: no answer in time. A plain `AbortError` is a cancel.
  if (
    error instanceof TypeError ||
    (error instanceof DOMException && error.name === 'TimeoutError')
  ) {
    return 'api.error.network';
  }
  if (error instanceof ApiError) {
    if (error.status === 401 || error.status === 403) {
      return 'api.error.unauthorized';
    }
    if (error.status >= 500) {
      return 'api.error.server';
    }
  }
  return 'api.error.unknown';
}

/**
 * Whether a failed API call means the server could not be reached or could not serve: no answer
 * (network error or timeout) or a 5xx (server, its database or a reverse proxy down). 401/403 and
 * other 4xx answers mean the server is there, so they are never "unreachable".
 */
export function isUnreachable(error: unknown): boolean {
  const key = apiErrorKey(error);
  return key === 'api.error.network' || key === 'api.error.server';
}
