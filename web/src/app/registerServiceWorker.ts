export interface ServiceWorkerRegistrar {
  register: (scriptURL: string, options?: RegistrationOptions) => Promise<unknown>;
}

export interface RegisterServiceWorkerEnv {
  isProd: boolean;
  isSecureContext: boolean;
  serviceWorker: ServiceWorkerRegistrar | undefined;
}

const defaultEnv = (): RegisterServiceWorkerEnv => ({
  isProd: import.meta.env.PROD,
  isSecureContext: window.isSecureContext,
  serviceWorker: 'serviceWorker' in navigator ? navigator.serviceWorker : undefined,
});

/**
 * Registers the classic app-shell service worker at `/sw.js` in production secure contexts.
 * Rejections are swallowed so registration failures never break app start-up.
 */
export function registerServiceWorker(env: RegisterServiceWorkerEnv = defaultEnv()): void {
  if (!env.isProd || !env.isSecureContext || !env.serviceWorker) {
    return;
  }
  void env.serviceWorker.register('/sw.js', { scope: '/', updateViaCache: 'none' }).catch(() => {
    // Registration failure (e.g. blocked by browser policy) is non-fatal.
  });
}
