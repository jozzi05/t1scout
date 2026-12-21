import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { Button } from '../Button/Button';
import { CloseMark } from '../Marks/CloseMark';
import { ToneMark, type ToneMarkTone } from '../Marks/ToneMark';

export type ToneMessageTone = ToneMarkTone;
export type ToneMessagePrefix = 'alert' | 'toast';

export interface ToneMessageDismiss {
  /** Translated accessible name for the icon-only dismiss button. */
  label: string;
  slot?: 'close';
  onPress?: () => void;
}

export interface ToneMessageProps {
  testIdPrefix: ToneMessagePrefix;
  tone: ToneMessageTone;
  /**
   * Renders the parent's title element (`<p>` for `Alert`, React Aria `Text slot="title"` for
   * `Toast`) containing the provided screen-reader tone word and layout classes so accessible
   * names include the tone.
   */
  title: (toneWord: ReactNode, className: string) => ReactNode;
  /** Optional description or body element supplied by the parent. */
  description?: ReactNode;
  /** Optional catalog `Button` action. */
  action?: ReactNode;
  /** Optional dismiss button configuration. */
  dismiss?: ToneMessageDismiss;
  /** Passed to the default content wrapper (`Alert` live-region mount trick). */
  contentAriaHidden?: boolean;
  /** Wraps the mark and text column (for example, React Aria `ToastContent`). */
  renderContent?: (content: ReactNode, className: string) => ReactNode;
}

const contentClasses = 'flex min-w-0 flex-1 items-start gap-3';
const titleClasses = 'text-base font-semibold';

const toneMarkClasses: Record<ToneMessageTone, string> = {
  info: 'text-primary',
  success: '',
  warning: '',
  critical: '',
};

const toneKeys: Record<
  ToneMessageTone,
  'tone.info' | 'tone.success' | 'tone.warning' | 'tone.critical'
> = {
  info: 'tone.info',
  success: 'tone.success',
  warning: 'tone.warning',
  critical: 'tone.critical',
};

const textColumnClasses = 'flex min-w-0 flex-1 flex-col gap-1';
const actionClasses = 'pt-2';
const dismissWrapClasses = 'shrink-0 rounded-md bg-surface-raised';

/**
 * Shared inner layout for `Alert` and `Toast`: decorative `ToneMark`, translated screen-reader
 * tone word passed into the parent's title element, optional description and action slots, and
 * an optional icon-only dismiss `Button`.
 */
export function ToneMessage({
  testIdPrefix,
  tone,
  title,
  description,
  action,
  dismiss,
  contentAriaHidden,
  renderContent,
}: ToneMessageProps) {
  const { t } = useTranslation();

  const toneWord = (
    <span data-testid={`${testIdPrefix}-tone-word`} className="sr-only">
      {t(toneKeys[tone])}
    </span>
  );

  const innerContent = (
    <>
      <ToneMark
        tone={tone}
        data-testid={`${testIdPrefix}-tone`}
        className={toneMarkClasses[tone]}
      />
      <div className={textColumnClasses}>
        {title(toneWord, titleClasses)}
        {description}
        {action !== undefined && (
          <div data-testid={`${testIdPrefix}-action`} className={actionClasses}>
            {action}
          </div>
        )}
      </div>
    </>
  );

  return (
    <>
      {renderContent ? (
        renderContent(innerContent, contentClasses)
      ) : (
        <div
          data-testid={`${testIdPrefix}-content`}
          aria-hidden={contentAriaHidden || undefined}
          className={contentClasses}
        >
          {innerContent}
        </div>
      )}
      {dismiss !== undefined && (
        <div className={tone === 'info' ? 'shrink-0' : dismissWrapClasses}>
          <Button
            {...(dismiss.slot !== undefined ? { slot: dismiss.slot } : {})}
            {...(dismiss.onPress !== undefined ? { onPress: dismiss.onPress } : {})}
            variant="quiet"
            aria-label={dismiss.label}
            data-testid={`${testIdPrefix}-dismiss`}
          >
            <CloseMark />
          </Button>
        </div>
      )}
    </>
  );
}
