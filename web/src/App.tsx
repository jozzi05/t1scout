import { RouterProvider } from '@tanstack/react-router';
import { useState } from 'react';

import { createAppRouter, type AppRouter } from './app/router';

export interface AppProps {
  router?: AppRouter;
}

/** Root application component mounting the TanStack Router instance. */
export function App({ router }: AppProps) {
  const [resolvedRouter] = useState(() => router ?? createAppRouter());
  return <RouterProvider router={resolvedRouter} />;
}
