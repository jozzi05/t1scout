export type HeadingLevel = 1 | 2 | 3 | 4 | 5 | 6;
export type HeadingSize = 'page' | 'section' | 'subsection' | 'label';

/** Visual text-scale classes for headings, independent of outline level. */
export const headingSizeClasses: Record<HeadingSize, string> = {
  page: 'font-heading text-3xl font-semibold',
  section: 'font-heading text-2xl font-semibold',
  subsection: 'font-heading text-xl font-semibold',
  label: 'font-heading text-lg font-semibold',
};
