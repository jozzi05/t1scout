import { createContext, useContext } from 'react';

export type ToastTone = 'info' | 'success' | 'warning' | 'critical';

export interface ToastMessage {
  tone: ToastTone;
  title: string;
  description?: string;
}

export interface ToastApi {
  show: (content: ToastMessage) => string;
  close: (key: string) => void;
}

export const ToastContext = createContext<ToastApi | null>(null);

/**
 * Returns stable `show` and `close` methods for the nearest `ToastProvider`.
 * Throws if called outside a `ToastProvider`.
 */
export function useToast(): ToastApi {
  const api = useContext(ToastContext);
  if (api === null) {
    throw new Error('useToast must be used within a ToastProvider.');
  }
  return api;
}
