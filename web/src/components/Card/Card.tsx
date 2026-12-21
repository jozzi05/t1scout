import { useId, type ReactNode } from 'react';

export type CardHeadingLevel = 2 | 3 | 4;

export interface CardProps {
  heading?: ReactNode;
  /** Defaults to 2. Never 1: the page owns the `h1`. */
  headingLevel?: CardHeadingLevel;
  /** When true and a heading is set, the card is a named `section` landmark. */
  landmark?: boolean;
  actions?: ReactNode;
  children: ReactNode;
  'data-testid'?: string;
}

const cardClasses =
  'flex flex-col gap-3 rounded-lg border border-border bg-surface-raised p-4 text-on-surface shadow-sm';

const headingClasses = 'font-heading text-lg font-semibold';

const headingTags = { 2: 'h2', 3: 'h3', 4: 'h4' } as const;

const headerWithHeadingClasses = 'flex items-start justify-between gap-2';
const headerActionsOnlyClasses = 'flex justify-end';
const actionsClasses = 'flex shrink-0 items-center gap-2';

/**
 * Raised container for a titled block of content. Not interactive: compose `Button` or a future
 * link inside `actions` or the body when the card needs a control.
 */
export function Card({
  heading,
  headingLevel = 2,
  landmark = false,
  actions,
  children,
  'data-testid': testId = 'card',
}: CardProps) {
  const headingId = useId();
  const hasHeading = heading != null;
  const hasActions = actions != null;
  const isLandmark = landmark && hasHeading;
  const HeadingTag = headingTags[headingLevel];
  const headerClasses = hasHeading ? headerWithHeadingClasses : headerActionsOnlyClasses;

  const body = (
    <>
      {(hasHeading || hasActions) && (
        <div data-testid="card-header" className={headerClasses}>
          {hasHeading && (
            <HeadingTag
              id={isLandmark ? headingId : undefined}
              data-testid="card-heading"
              className={headingClasses}
            >
              {heading}
            </HeadingTag>
          )}
          {hasActions && (
            <div data-testid="card-actions" className={actionsClasses}>
              {actions}
            </div>
          )}
        </div>
      )}
      <div data-testid="card-body">{children}</div>
    </>
  );

  if (isLandmark) {
    return (
      <section data-testid={testId} aria-labelledby={headingId} className={cardClasses}>
        {body}
      </section>
    );
  }

  return (
    <div data-testid={testId} className={cardClasses}>
      {body}
    </div>
  );
}
