import type { ReactNode } from 'react';
import {
  Button,
  Disclosure as AriaDisclosure,
  DisclosurePanel,
  Heading,
} from 'react-aria-components';

export type DisclosureHeadingLevel = 2 | 3 | 4 | 5 | 6;

export interface DisclosureProps {
  /** Heading and trigger button label, translated by the caller. */
  title: string;
  /** Semantic heading level (2–6) fitting the surrounding page outline. Defaults to 3. */
  headingLevel?: DisclosureHeadingLevel;
  isExpanded?: boolean;
  defaultExpanded?: boolean;
  onExpandedChange?: (isExpanded: boolean) => void;
  children: ReactNode;
  'data-testid'?: string;
}

const triggerClasses =
  'flex min-h-11 w-full cursor-pointer items-center gap-2 py-2 text-left text-base font-medium text-on-surface';

const chevronClasses = 'size-4 shrink-0 group-data-expanded:rotate-90';

const panelClasses = 'text-base text-on-surface';

/**
 * Expandable section built on React Aria `Disclosure`, `Heading`, `Button` and `DisclosurePanel`.
 * Expansion state is conveyed via `aria-expanded` and chevron direction, never colour alone.
 */
export function Disclosure({
  title,
  headingLevel = 3,
  isExpanded,
  defaultExpanded,
  onExpandedChange,
  children,
  'data-testid': testId = 'disclosure',
}: DisclosureProps) {
  return (
    <AriaDisclosure
      data-testid={testId}
      className="group"
      {...(isExpanded !== undefined ? { isExpanded } : {})}
      {...(defaultExpanded !== undefined ? { defaultExpanded } : {})}
      {...(onExpandedChange !== undefined ? { onExpandedChange } : {})}
    >
      <Heading level={headingLevel} data-testid={`${testId}-heading`}>
        <Button slot="trigger" data-testid={`${testId}-trigger`} className={triggerClasses}>
          <svg
            aria-hidden="true"
            viewBox="0 0 16 16"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
            className={chevronClasses}
          >
            <path d="M6 4l4 4-4 4" />
          </svg>
          {title}
        </Button>
      </Heading>
      <DisclosurePanel data-testid={`${testId}-panel`} className={panelClasses}>
        <div className="pt-2">{children}</div>
      </DisclosurePanel>
    </AriaDisclosure>
  );
}
