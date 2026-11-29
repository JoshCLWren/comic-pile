import type { ReactNode } from 'react'

/**
 * Shared sign-in / register / password-recovery shell. The form, error and
 * success contents stay owned by each page so validation, reset tokens, CSRF,
 * rate-limit and redirect behavior are untouched; only the presentation frame
 * is centralized.
 */
export default function PublicAuthShell({
  title,
  description,
  children,
  footer,
  testId,
}: {
  title: string
  description?: ReactNode
  children: ReactNode
  footer?: ReactNode
  testId?: string
}) {
  return (
    <div className="flex min-h-[70vh] items-center justify-center py-6" data-testid={testId}>
      <div className="w-full max-w-md space-y-6">
        <header className="space-y-2 text-center">
          <p className="text-[10px] font-black uppercase tracking-[0.24em] text-[var(--theme-primary-action)]">
            Comic Pile · Roll to read. Rotate your stack.
          </p>
          <h1 className="text-2xl font-black uppercase tracking-tight text-[var(--theme-text-primary)] md:text-3xl">
            {title}
          </h1>
          {description && (
            <p className="text-sm text-[var(--theme-text-muted)]">{description}</p>
          )}
        </header>
        <div className="surface-panel space-y-6 rounded-2xl p-6">{children}</div>
        {footer && (
          <div className="space-y-2 text-center text-sm text-[var(--theme-text-muted)]">
            {footer}
          </div>
        )}
      </div>
    </div>
  )
}

/** Consistent primary action for every public form. */
export function PublicPrimaryButton({
  children,
  disabled,
  testId,
}: {
  children: ReactNode
  disabled?: boolean
  testId?: string
}) {
  return (
    <button
      type="submit"
      disabled={disabled}
      data-testid={testId}
      className="h-12 w-full rounded-xl bg-[var(--theme-primary-action)] text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] disabled:cursor-not-allowed disabled:opacity-50 focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
    >
      {children}
    </button>
  )
}

/** Consistent inline error treatment that never relies on color alone. */
export function PublicFormError({ children }: { children: ReactNode }) {
  return (
    <div
      role="alert"
      className="rounded-xl border border-[var(--theme-danger)]/30 bg-[var(--theme-danger)]/10 px-4 py-3"
    >
      <p className="text-sm font-medium text-[var(--theme-danger)]">{children}</p>
    </div>
  )
}
