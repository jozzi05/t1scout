// Classify a t1scout comparison. Pure: markers + match/diff/error/status → outcome.

/**
 * @param {{pending?: boolean, differs?: object}|undefined} markers  the case's `t1scout` object
 * @param {{error?: string, differences?: string[], status?: number}} result
 * @returns {'pass'|'pending'|'intended'|'stale'|'fail'}
 */
export function outcome(markers, { error, differences = [], status } = {}) {
  const pending = markers?.pending === true;
  const differs = markers?.differs != null;
  const crashed = Boolean(error);
  const matched = !crashed && differences.length === 0;
  const serverError = Number.isInteger(status) && status >= 500;

  if (pending) return matched ? 'stale' : 'pending';
  if (differs) {
    if (crashed || serverError) return 'fail';
    return matched ? 'stale' : 'intended';
  }
  return matched ? 'pass' : 'fail';
}

/** Stale markers and unexpected failures fail the run; pending and intended do not. */
export function outcomeFailed(kind) {
  return kind === 'fail' || kind === 'stale';
}
