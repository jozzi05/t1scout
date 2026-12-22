import { createContext, useContext } from 'react';

type SetRouteError = (hasError: boolean) => void;

const noop: SetRouteError = () => {};

/**
 * Allows the router's error boundary adapter to inform `AppLayout` while a route error fallback is
 * mounted, keeping `AppLayout` as the single owner of `document.title`.
 */
export const RouteErrorContext = createContext<SetRouteError>(noop);

export function useSetRouteError(): SetRouteError {
  return useContext(RouteErrorContext);
}
