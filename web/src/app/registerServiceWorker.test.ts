import { describe, expect, test, vi } from 'vitest';

import { registerServiceWorker } from './registerServiceWorker';

describe('registerServiceWorker', () => {
  test('does not register outside production builds', () => {
    const register = vi.fn(() => Promise.resolve({}));
    registerServiceWorker({
      isProd: false,
      isSecureContext: true,
      serviceWorker: { register },
    });
    expect(register).not.toHaveBeenCalled();
  });

  test('does not register when serviceWorker is unavailable', () => {
    expect(() => {
      registerServiceWorker({
        isProd: true,
        isSecureContext: true,
        serviceWorker: undefined,
      });
    }).not.toThrow();
  });

  test('does not register in an insecure context', () => {
    const register = vi.fn(() => Promise.resolve({}));
    registerServiceWorker({
      isProd: true,
      isSecureContext: false,
      serviceWorker: { register },
    });
    expect(register).not.toHaveBeenCalled();
  });

  test('registers /sw.js as a classic script with root scope and updateViaCache none', () => {
    const register = vi.fn(() => Promise.resolve({}));
    registerServiceWorker({
      isProd: true,
      isSecureContext: true,
      serviceWorker: { register },
    });
    expect(register).toHaveBeenCalledExactlyOnceWith('/sw.js', {
      scope: '/',
      updateViaCache: 'none',
    });
  });

  test('swallows registration rejections without throwing', async () => {
    const register = vi.fn(() => Promise.reject(new Error('blocked')));
    expect(() => {
      registerServiceWorker({
        isProd: true,
        isSecureContext: true,
        serviceWorker: { register },
      });
    }).not.toThrow();
    await Promise.resolve();
    expect(register).toHaveBeenCalledOnce();
  });
});
