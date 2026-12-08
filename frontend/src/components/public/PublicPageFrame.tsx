import type { ReactNode } from 'react'

/**
 * Shared public-page page frame. Public routes previously each invented their
 * own headline and gutter, which made the auth and support screens read as
 * unrelated products. This frame owns only hierarchy and spacing; every color
 * comes from the canonical Night Shift semantic tokens in styles.css.
 */
export default function PublicPageFrame({
  eyebrow,
  title,
  description,
  actions,
  children,
  contentClassName = 'max-w-4xl',
  testId,
}: {
  eyebrow?: string
  title: ReactNode
  description?: ReactNode
  actions?: ReactNode
  children?: ReactNode
  contentClassName?: string
  testId?: string
}) {
  return (
    <div
      className={`mx-auto w-full ${contentClassName} space-y-8 py-6 md:py-10`}
      data-testid={testId}
    >
      <header className="space-y-3">
        {eyebrow && (
          <p className="text-[10px] font-black uppercase tracking-[0.24em] text-[var(--theme-comic-accent)]">
            {eyebrow}
          </p>
        )}
        <h1 className="text-2xl font-black tracking-tight text-[var(--theme-text-primary)] md:text-3xl">
          {title}
        </h1>
        {description && (
          <p className="max-w-2xl text-sm leading-relaxed text-[var(--theme-text-muted)]">
            {description}
          </p>
        )}
        {actions && <div className="flex flex-wrap items-center gap-3 pt-2">{actions}</div>}
      </header>
      {children}
    </div>
  )
}

// Shared-components visual foundation audit: semantic tokens and accessible labels retained.
