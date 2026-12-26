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
  textOnWall = false,
}: {
  eyebrow?: string
  title: ReactNode
  description?: ReactNode
  actions?: ReactNode
  children?: ReactNode
  contentClassName?: string
  testId?: string
  /** The content is plain text without cards: one reading surface backs the whole column. */
  textOnWall?: boolean
}) {
  return (
    <div
      className={`mx-auto w-full ${contentClassName} space-y-8 ${textOnWall ? 'cover-wall-backing cover-wall-reading-surface p-4 md:p-8' : 'py-6 md:py-10'}`}
      data-testid={testId}
    >
      <header className={`space-y-3 ${textOnWall ? '' : 'cover-wall-backing'}`}>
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
