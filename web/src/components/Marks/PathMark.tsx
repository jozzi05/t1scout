import type { MarkPath } from './glucoseMarkPaths';

export interface PathMarkProps {
  path: MarkPath;
  /** Size and colour classes; the shape uses `currentColor`. */
  className: string;
}

/** Decorative (`aria-hidden`) shape from `glucoseMarkPaths.ts`: filled, or outlined with a 2-unit stroke. */
export function PathMark({ path, className }: PathMarkProps) {
  return (
    <svg viewBox="0 0 20 20" className={className} aria-hidden="true" focusable="false">
      {path.outlined ? (
        <path d={path.d} fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" />
      ) : (
        <path d={path.d} fill="currentColor" />
      )}
    </svg>
  );
}
