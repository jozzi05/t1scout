import { describe, expect, test } from 'vitest';

import { ApiError, apiErrorKey, isUnreachable } from './errors';
import { defaultShouldRetry } from './queryClient';

describe('apiErrorKey', () => {
  test.each([
    { label: '401', error: new ApiError(401), expectedKey: 'api.error.unauthorized' },
    { label: '403', error: new ApiError(403), expectedKey: 'api.error.unauthorized' },
    { label: '500', error: new ApiError(500), expectedKey: 'api.error.server' },
    { label: '503', error: new ApiError(503), expectedKey: 'api.error.server' },
    { label: '404', error: new ApiError(404), expectedKey: 'api.error.unknown' },
    {
      label: 'TypeError (network)',
      error: new TypeError('Failed to fetch'),
      expectedKey: 'api.error.network',
    },
    {
      label: 'TimeoutError',
      error: new DOMException('Timed out', 'TimeoutError'),
      expectedKey: 'api.error.network',
    },
    { label: 'plain Error', error: new Error('Unexpected JSON'), expectedKey: 'api.error.unknown' },
  ])('maps $label to $expectedKey', ({ error, expectedKey }) => {
    expect(apiErrorKey(error)).toBe(expectedKey);
  });
});

describe('defaultShouldRetry', () => {
  test.each([
    { label: '401', error: new ApiError(401), expected: false },
    { label: '403', error: new ApiError(403), expected: false },
    { label: '404', error: new ApiError(404), expected: false },
    { label: '500', error: new ApiError(500), expected: true },
    { label: '503', error: new ApiError(503), expected: true },
    { label: 'TypeError (network)', error: new TypeError('Failed to fetch'), expected: true },
    { label: 'plain Error', error: new Error('Unexpected JSON'), expected: true },
  ])('retries $label on first failure: $expected', ({ error, expected }) => {
    expect(defaultShouldRetry(0, error)).toBe(expected);
    expect(defaultShouldRetry(1, error)).toBe(false);
  });
});

describe('ApiError', () => {
  test('never includes a response body in message or toString', () => {
    const error = new ApiError(503);
    expect(error.name).toBe('ApiError');
    expect(error.status).toBe(503);
    expect(error.message).toBe('HTTP 503');
    expect(error.toString()).toBe('ApiError: HTTP 503');
  });
});

describe('isUnreachable', () => {
  test.each([
    { label: 'TypeError (network)', error: new TypeError('Failed to fetch'), expected: true },
    {
      label: 'TimeoutError',
      error: new DOMException('Timed out', 'TimeoutError'),
      expected: true,
    },
    {
      label: 'AbortError (cancelled)',
      error: new DOMException('Cancelled', 'AbortError'),
      expected: false,
    },
    { label: '500', error: new ApiError(500), expected: true },
    { label: '502', error: new ApiError(502), expected: true },
    { label: '503', error: new ApiError(503), expected: true },
    { label: '504', error: new ApiError(504), expected: true },
    { label: '401', error: new ApiError(401), expected: false },
    { label: '403', error: new ApiError(403), expected: false },
    { label: '404', error: new ApiError(404), expected: false },
    { label: 'plain Error', error: new Error('Missing body'), expected: false },
  ])('$label is unreachable: $expected', ({ error, expected }) => {
    expect(isUnreachable(error)).toBe(expected);
  });
});
