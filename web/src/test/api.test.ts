import { describe, expect, test } from 'vitest';

import { createMockApiClient } from './api';

describe('createMockApiClient', () => {
  test('returns typed JSON for a mocked route through openapi-fetch', async () => {
    const client = createMockApiClient({
      '/healthz': {
        get: () => ({ status: 200, body: { status: 'ok' } }),
      },
    });

    const { data, response } = await client.GET('/healthz');
    expect(response.status).toBe(200);
    expect(data).toEqual({ status: 'ok' });
  });

  test('rejects and records unmocked requests for the guard check', async () => {
    const client = createMockApiClient({});

    await expect(
      // Force an unmocked path to verify the runtime guard regardless of generated routes.
      client.GET('/x' as '/healthz'),
    ).rejects.toThrow('Unmocked API request: GET /x');

    expect(() => {
      client.assertNoUnmockedRequests();
    }).toThrow('Unmocked API request: GET /x');
  });
});
