import { useRef, type ReactNode } from 'react';
import { Form as AriaForm, type FormProps as AriaFormProps } from 'react-aria-components';

type FormSubmitEvent = Parameters<NonNullable<AriaFormProps['onSubmit']>>[0];

export type FormProps = Omit<AriaFormProps, 'className' | 'style' | 'onSubmit' | 'action'> & {
  /** True while a save is in flight: submit events are dropped (preventDefault, handler not called). */
  isPending?: boolean;
  /** Called with the submit event when neither pending nor in flight; default navigation is always prevented. Return the save promise to lock submits until it settles. */
  onSubmit: (event: FormSubmitEvent) => unknown;
  children: ReactNode;
  'data-testid'?: string;
};

const formClasses = 'flex flex-col items-start gap-4';

function isThenable(value: unknown): value is PromiseLike<unknown> {
  return typeof (value as { then?: unknown } | null | undefined)?.then === 'function';
}

/**
 * Form wrapper built on React Aria `Form` that prevents default navigation and drops submits
 * while a save is in flight.
 *
 * Every form that writes data uses `Form`; return the save promise (e.g. `mutation.mutateAsync(...)`)
 * or pass `isPending`; returning the promise also closes the gap before the re-render. A rejected promise only releases the lock: the caller shows the error (mutation state or `validationErrors`).
 */
export function Form({
  isPending = false,
  onSubmit,
  children,
  'data-testid': testId = 'form',
  ...props
}: FormProps) {
  const inFlight = useRef(false);

  const handleSubmit = (event: FormSubmitEvent) => {
    event.preventDefault();
    if (isPending || inFlight.current) return;

    const result: unknown = onSubmit(event);
    if (isThenable(result)) {
      inFlight.current = true;
      const release = () => {
        inFlight.current = false;
      };
      result.then(release, release);
    }
  };

  return (
    <AriaForm {...props} onSubmit={handleSubmit} data-testid={testId} className={formClasses}>
      {children}
    </AriaForm>
  );
}
