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
  if (error instanceof TypeError) {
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
