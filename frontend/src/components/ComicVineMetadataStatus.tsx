import type { ComicVineMetadataHydrationState } from '../hooks/useComicVineMetadataHydration'
import { useAdminFlag } from './Tags/useAdminFlag'

interface ComicVineMetadataStatusProps {
  state: ComicVineMetadataHydrationState
  reading?: boolean
}

export default function ComicVineMetadataStatus({ state, reading = false }: ComicVineMetadataStatusProps) {
  const { presentation, isHydrating, retryLocked, canRetry } = state
  // #7635: the reader's view never calls ComicVine on open. The explicit
  // provider refresh stays available only as an admin action; a missing detail
  // is one quiet line with no spinner and no retry loop.
  const isAdmin = useAdminFlag()
  if (!isHydrating && (!presentation || !state.message)) return null

  const idle = presentation === 'not_hydrated'
  const empty = presentation === 'no_credits'
  const complete = presentation === 'complete'
  const readerMessage = idle ? "Creator details aren't available yet."
    : empty ? 'No creator credits listed.'
    : complete ? 'Creator details updated.' : "Creator details aren't available right now."
  const message = reading ? readerMessage : state.message
  const showRetry = canRetry && (!reading || (isAdmin && !isHydrating))

  return (
    <div role="status" aria-live="polite" aria-busy={isHydrating} className="space-y-1">
      {isHydrating ? (
        <div data-testid="creator-status-hydrating" aria-label="Loading creator details" role="group">
          <span aria-hidden="true" className="block h-3 w-24 rounded bg-[var(--theme-border)] motion-safe:animate-pulse" />
        </div>
      ) : message && (
        <p className="text-[11px] text-[var(--theme-text-muted)]" data-testid={`creator-status-${presentation}`}>
          {message}
        </p>
      )}
      {showRetry && (
        <button
          type="button"
          onClick={() => void state.retry()}
          disabled={isHydrating || retryLocked}
          data-testid="creator-metadata-retry"
          className="inline-flex min-h-8 items-center rounded-lg px-2 text-xs font-bold text-[var(--theme-primary-action)] hover:bg-[var(--theme-bg-hover)] focus:ring-2 focus:ring-[var(--theme-focus-ring)] disabled:opacity-50"
        >
          {reading ? (idle ? 'Refresh from ComicVine' : 'Try again') : retryLocked
            ? `Retry in ${state.retryAfterSeconds ?? 0}s` : 'Retry refresh'}
        </button>
      )}
    </div>
  )
}
