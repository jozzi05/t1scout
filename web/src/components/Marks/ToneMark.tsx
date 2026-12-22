import { Icon, type IconName } from '../Icon/Icon';

export type ToneMarkTone = 'info' | 'success' | 'warning' | 'critical';

export interface ToneMarkProps {
  tone: ToneMarkTone;
  className?: string;
  'data-testid'?: string;
}

const defaultClasses = 'inline-flex shrink-0';

const toneIcons: Record<ToneMarkTone, IconName> = {
  info: 'info',
  success: 'check',
  warning: 'triangle-alert',
  critical: 'octagon-x',
};

/**
 * Decorative tone mark (`aria-hidden`) shared by `Pill`, `Alert` and `Toast`. Always pair with
 * a translated tone word so tone is never conveyed by colour or shape alone.
 */
export function ToneMark({ tone, className, 'data-testid': testId }: ToneMarkProps) {
  return (
    <span
      data-testid={testId}
      aria-hidden="true"
      className={className ? `${defaultClasses} ${className}` : defaultClasses}
    >
      <Icon name={toneIcons[tone]} />
    </span>
  );
}
