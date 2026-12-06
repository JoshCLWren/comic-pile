import { Link, Navigate, useLocation } from 'react-router-dom'
import { ArrowLeftIcon } from '@heroicons/react/24/outline'
import PublicPageFrame from '../components/public/PublicPageFrame'
import CoverStackHero from '../components/public/CoverStackHero'

export default function NotFoundPage() {
  const { pathname } = useLocation()

  // #6205 retired the standalone Identity Inbox. Old deep links land on the
  // canonical Queue collection-maintenance view; no inbox route, page or
  // static shell is restored to make that redirect work.
  if (pathname.replace(/\/+$/, '') === '/identity-inbox') {
    return <Navigate to="/queue" replace />
  }

  return (
    <div data-app-shell-ready>
      <PublicPageFrame
        eyebrow="Comic Pile · Off the reading path"
        title="Page not found"
        description="The path you requested does not exist. It may have been moved or removed."
        contentClassName="max-w-2xl"
        actions={
          <Link
            to="/"
            className="inline-flex items-center gap-2 rounded-lg bg-[var(--theme-primary-action)] px-4 py-2 text-sm font-bold text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] focus:outline-none focus:ring-2 focus:ring-[var(--theme-focus-ring)]"
          >
            <ArrowLeftIcon className="h-4 w-4" aria-hidden="true" />
            Back to Roll
          </Link>
        }
      >
        <section className="surface-panel rounded-2xl p-6" aria-label="Back to your stack">
          <CoverStackHero />
          <p className="text-center text-sm text-[var(--theme-text-muted)]">
            Your queue is still where you left it. Head back to the roll and pick up the stack.
          </p>
        </section>
      </PublicPageFrame>
    </div>
  )
}
