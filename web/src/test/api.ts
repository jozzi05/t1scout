import { onTestFinished } from 'vitest';

import { createApiClient, type ApiClient } from '../api/client';
import type { paths } from '../api/schema';

type HttpMethod = 'get' | 'put' | 'post' | 'delete' | 'options' | 'head' | 'patch' | 'trace';

type JsonContent<R> = R extends { content: { 'application/json': infer Body } } ? Body : unknown;

type OperationResponses<P extends keyof paths, M extends HttpMethod> = paths[P][M] extends {
  responses: infer R;
}
  ? R
  : never;

type ResponseBody<P extends keyof paths, M extends HttpMethod> =
  OperationResponses<P, M> extends never
    ? unknown
    : {
        [S in keyof OperationResponses<P, M>]: JsonContent<OperationResponses<P, M>[S]>;
      }[keyof OperationResponses<P, M>];

export interface MockApiResponse<T> {
  status?: number;
  body: T;
  headers?: HeadersInit;
}

export type MockApiHandler<T> = (
  request: Request,
) => MockApiResponse<T> | Response | Promise<MockApiResponse<T> | Response>;

export type MockApiHandlers = {
  [P in keyof paths]?: {
    [M in HttpMethod as paths[P][M] extends undefined ? never : M]?: MockApiHandler<
      ResponseBody<P, M>
    >;
  };
};

export interface MockApiClient extends ApiClient {
  /** Throws if any unmocked request was made since the last check, then clears the record. */
  assertNoUnmockedRequests: () => void;
}

function isMockResponse(value: unknown): value is MockApiResponse<unknown> {
  return !(value instanceof Response);
}

/**
 * Creates a mocked typed `ApiClient` for tests. Call inside a test or `beforeEach`:
 * it registers `onTestFinished` to fail the test via `assertNoUnmockedRequests()`.
 * Matches on `request.method` and `new URL(request.url).pathname`; unmocked requests
 * reject and are recorded for that check.
 */
export function createMockApiClient(handlers: MockApiHandlers): MockApiClient {
  const unmocked: string[] = [];

  const assertNoUnmockedRequests = () => {
    if (unmocked.length > 0) {
      const calls = unmocked.join(', ');
      unmocked.length = 0;
      throw new Error(`Unmocked API request: ${calls}`);
    }
  };

  onTestFinished(assertNoUnmockedRequests);

  const mockFetch: typeof globalThis.fetch = async (input, init) => {
    const request = input instanceof Request ? input : new Request(input, init);
    const method = request.method.toLowerCase() as HttpMethod;
    const pathname = new URL(request.url, window.location.origin).pathname;

    const pathHandlers = (handlers as Record<string, Partial<Record<HttpMethod, unknown>>>)[
      pathname
    ];
    const handler = pathHandlers?.[method] as MockApiHandler<unknown> | undefined;

    if (!handler) {
      const label = `${request.method.toUpperCase()} ${pathname}`;
      unmocked.push(label);
      return Promise.reject(new Error(`Unmocked API request: ${label}`));
    }

    const result = await handler(request);
    if (!isMockResponse(result)) {
      return result;
    }

    const headers = new Headers(result.headers);
    if (!headers.has('content-type')) {
      headers.set('content-type', 'application/json');
    }
    return new Response(JSON.stringify(result.body), {
      status: result.status ?? 200,
      headers,
    });
  };

  const client = createApiClient({ fetch: mockFetch });
  return Object.assign(client, { assertNoUnmockedRequests });
}
