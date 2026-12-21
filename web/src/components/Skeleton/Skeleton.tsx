import { useTranslation } from 'react-i18next';

export type SkeletonProps = (
  | {
      shape?: 'text';
      /** Number of text lines. Defaults to 3. Values below 1, including 0 and NaN, render one line. */
      lines?: number;
    }
  | {
      shape: 'block';
    }
) & {
  'data-testid'?: string;
};

const rootClasses = 'flex w-full flex-col';
const barsWrapperClasses = 'flex flex-col gap-2';
const barClasses = 'rounded-sm border border-transparent bg-border motion-safe:animate-pulse';
const lineClasses = `${barClasses} h-4 w-full`;
const lastLineClasses = `${barClasses} h-4 w-2/3`;
const blockClasses =
  'h-40 w-full rounded-md border border-transparent bg-border motion-safe:animate-pulse';

function lineCount(lines: number | undefined): number {
  const raw = lines === undefined ? 3 : Math.floor(lines);
  if (!Number.isFinite(raw) || raw < 1) {
    return 1;
  }
  return raw;
}

/**
 * Placeholder for one loading region. The root is a `status` live region that contains the
 * translated loading text; the bars are decorative and hidden from assistive technology.
 */
export function Skeleton(props: SkeletonProps) {
  const { t } = useTranslation();
  const testId = props['data-testid'] ?? 'skeleton';
  const isBlock = props.shape === 'block';
  const lines = isBlock ? 0 : lineCount(props.lines);

  return (
    <div data-testid={testId} role="status" className={rootClasses}>
      <span className="sr-only" data-testid="skeleton-loading">
        {t('skeleton.loading')}
      </span>
      <div aria-hidden="true" className={isBlock ? undefined : barsWrapperClasses}>
        {isBlock ? (
          <div data-testid="skeleton-block" className={blockClasses} />
        ) : (
          Array.from({ length: lines }, (_, index) => (
            <div
              key={index}
              data-testid="skeleton-line"
              className={index === lines - 1 ? lastLineClasses : lineClasses}
            />
          ))
        )}
      </div>
    </div>
  );
}
