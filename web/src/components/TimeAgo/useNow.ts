import { useEffect, useState } from 'react';

/**
 * Returns the current time and updates it every `intervalMs` while `enabled` is true.
 * Clears the timer on unmount and restarts it if `intervalMs` or `enabled` changes.
 */
export function useNow(intervalMs = 60_000, enabled = true): Date {
  const [now, setNow] = useState<Date>(() => new Date());

  useEffect(() => {
    if (!enabled) {
      return;
    }
    const tick = () => {
      setNow(new Date());
    };
    const immediateId = window.setTimeout(tick, 0);
    const id = window.setInterval(tick, intervalMs);
    return () => {
      window.clearTimeout(immediateId);
      window.clearInterval(id);
    };
  }, [intervalMs, enabled]);

  return now;
}
