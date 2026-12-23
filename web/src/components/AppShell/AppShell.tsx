import { useCallback, useState, useSyncExternalStore, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';

import { isColorSchemePreference, type ColorSchemePreference } from '../../theme/colorScheme';
import { Button } from '../Button/Button';
import { Dialog, DialogTrigger } from '../Dialog/Dialog';
import { Icon } from '../Icon/Icon';
import { Link } from '../Link/Link';
import { RadioGroup } from '../RadioGroup/RadioGroup';

export interface AppShellNavItem {
  id: string;
  label: string;
  href: string;
}

export interface AppShellProps {
  navItems: readonly AppShellNavItem[];
  currentNavId?: string;
  colorScheme: ColorSchemePreference;
  onColorSchemeChange: (value: ColorSchemePreference) => void;
  /**
   * App-wide connection state only (e.g. an `Alert` while offline), shown first inside `main`.
   * The `role="status"` region is always rendered, so content inserted later is announced
   * politely. The content must not announce itself (no `Alert announce`).
   */
  status?: ReactNode;
  children: ReactNode;
  'data-testid'?: string;
}

// Keep in step with Tailwind's lg breakpoint.
const desktop = window.matchMedia('(min-width: 64rem)');

function PhoneMenu({ id, children }: { id: string; children: (close: () => void) => ReactNode }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const subscribe = useCallback((notify: () => void) => {
    function onChange() {
      // Don't reopen the dialog when returning to the phone layout.
      if (desktop.matches) setOpen(false);
      notify();
    }
    desktop.addEventListener('change', onChange);
    return () => {
      desktop.removeEventListener('change', onChange);
    };
  }, []);
  const isDesktop = useSyncExternalStore(subscribe, () => desktop.matches);

  return (
    <div className="lg:hidden">
      <DialogTrigger isOpen={open && !isDesktop} onOpenChange={setOpen}>
        <Button variant="quiet" data-testid="app-shell-menu-button">
          <Icon name="menu" />
          {t('appShell.menu')}
        </Button>
        <Dialog
          title={t('appShell.menu')}
          data-testid={id}
          isDismissable
          actions={({ close }) => (
            <Button variant="secondary" onPress={close} data-testid="app-shell-menu-close">
              {t('appShell.closeMenu')}
            </Button>
          )}
        >
          {({ close }) => children(close)}
        </Dialog>
      </DialogTrigger>
    </div>
  );
}

/** One shell per document. The page supplies the level-one heading inside main. */
export function AppShell({
  navItems,
  currentNavId,
  colorScheme,
  onColorSchemeChange,
  status,
  children,
  'data-testid': testId = 'app-shell',
}: AppShellProps) {
  const { t } = useTranslation();
  const themeLabel = t('appShell.colorScheme.label');

  function navigation(close?: () => void) {
    return (
      <nav
        aria-label={t('appShell.navLabel')}
        data-testid={close ? 'app-shell-menu-nav' : 'app-shell-nav'}
        className="flex flex-col gap-1 rounded-md bg-surface"
      >
        {navItems.map(({ id, label, href }) => (
          <Link
            key={id}
            variant="nav"
            href={href}
            isCurrent={id === currentNavId}
            {...(close && { onPress: close })}
            data-testid={`app-shell-nav-link-${id}`}
          >
            {label}
          </Link>
        ))}
      </nav>
    );
  }

  const themeOptions = [
    { id: 'system', label: t('appShell.colorScheme.system') },
    { id: 'light', label: t('appShell.colorScheme.light') },
    { id: 'dark', label: t('appShell.colorScheme.dark') },
  ];

  function themeChoice(inMenu: boolean) {
    return (
      <RadioGroup
        data-testid={inMenu ? 'app-shell-menu-color-scheme' : 'app-shell-color-scheme'}
        label={themeLabel}
        items={themeOptions}
        value={colorScheme}
        onChange={(value) => {
          if (isColorSchemePreference(value)) onColorSchemeChange(value);
        }}
      />
    );
  }

  return (
    <div
      data-testid={testId}
      data-color-scheme={colorScheme === 'system' ? undefined : colorScheme}
      className="flex min-h-dvh flex-col bg-surface font-body text-on-surface"
    >
      <div className="absolute start-0 top-0 z-10">
        <div className="sr-only bg-surface-raised focus-within:not-sr-only focus-within:px-2 focus-within:py-5">
          <Link href="#main-content" data-testid="app-shell-skip-link">
            {t('appShell.skipToContent')}
          </Link>
        </div>
      </div>
      <header
        data-testid="app-shell-header"
        className="flex min-h-16 items-center justify-between gap-2 border-b border-border bg-surface-raised px-4 py-2 lg:px-6"
      >
        <span data-testid="app-shell-brand" className="font-heading text-xl font-semibold">
          {t('app.name')}
        </span>
        <PhoneMenu id={`${testId}-menu`}>
          {(close) => (
            <div className="flex flex-col gap-4">
              {navigation(close)}
              {themeChoice(true)}
            </div>
          )}
        </PhoneMenu>
      </header>
      <div className="flex flex-1">
        <div className="hidden w-64 shrink-0 flex-col gap-6 border-e border-border bg-surface-raised p-4 lg:flex">
          {navigation()}
          <section
            aria-label={themeLabel}
            data-testid="app-shell-theme-region"
            className="border-t border-border px-4 pt-4"
          >
            {themeChoice(false)}
          </section>
        </div>
        <main
          id="main-content"
          tabIndex={-1}
          data-testid="app-shell-main"
          className="min-w-0 flex-1 p-4 lg:p-6"
        >
          <div role="status" data-testid="app-shell-status" className="max-w-5xl not-empty:mb-4">
            {status}
          </div>
          <div className="flex max-w-5xl flex-col gap-2">{children}</div>
        </main>
      </div>
    </div>
  );
}
