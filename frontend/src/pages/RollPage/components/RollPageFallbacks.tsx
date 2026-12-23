import { ExclamationTriangleIcon } from '@heroicons/react/24/outline'

interface RollLoadingProps {
  isRetrying: boolean
  onRetry: () => void
}

/**
 * Full-page splash while the first Roll scoped load settles.
 *
 * A timed-out scoped read stays pending through the shared retry policy
 * (issue #3429). Once an attempt has failed, say so and offer recovery
 * instead of holding a bare spinner until retries exhaust. `isRetrying`
 * stays true across a user-initiated retry, so pressing Retry never drops
 * the user back onto the bare splash.
 */
export function RollLoading({ isRetrying, onRetry }: RollLoadingProps) {
  if (isRetrying) {
    return (
      <div className="min-h-screen flex flex-col items-center justify-center p-4">
        <div className="text-center space-y-4">
          <p
            role="status"
            className="text-center text-sm text-[var(--theme-text-muted)]"
          >
            Still loading… your library is safe.
          </p>
          <button
            type="button"
            onClick={onRetry}
            className="px-4 py-2 bg-[var(--theme-warning)]/20 border border-[var(--theme-warning)]/50 rounded-lg text-xs font-semibold text-[var(--theme-warning)] hover:bg-[var(--theme-warning)]/30 transition-colors"
          >
            Retry
          </button>
        </div>
      </div>
    )
  }
  return (
    <div className="text-center py-10 text-sm text-[var(--theme-text-muted)]">
      <span className="cover-wall-backing inline-block px-3 py-1">Loading...</span>
    </div>
  )
}

interface RollSessionErrorProps {
  errorDetail: string
  status: number | null
  onRetry: () => void
  onLogin: () => void
}

/**
 * Full-page failure for a page with no Roll state at all, or an expired
 * session. A failed refetch over cached state stays on the page: the
 * committed pool projection withholds whatever it cannot vouch for (#6029).
 * A 404 is different: the scoped reads are read-only and a sessionless reader
 * still gets a usable Roll page from the scoped resources; the first Roll
 * write initializes the session server-side (#4490, #6497).
 */
export function RollSessionError({ errorDetail, status, onRetry, onLogin }: RollSessionErrorProps) {
  return (
    <div className="min-h-screen flex flex-col items-center justify-center p-4">
      <div className="text-center space-y-4">
        <ExclamationTriangleIcon className="mx-auto h-12 w-12 text-[var(--theme-warning)]" aria-hidden="true" />
        <h2 className="text-xl font-bold text-[var(--theme-text-primary)]">Session Error</h2>
        <p className="text-sm text-[var(--theme-text-muted)]">{errorDetail}</p>
        {status === 401 ? (
          <button
            onClick={onLogin}
            className="px-4 py-2 bg-[var(--theme-warning)]/20 border border-[var(--theme-warning)]/50 rounded-lg text-xs font-semibold text-[var(--theme-warning)] hover:bg-[var(--theme-warning)]/30 transition-colors"
          >
            Go to Login
          </button>
        ) : (
          <button
            onClick={onRetry}
            className="px-4 py-2 bg-[var(--theme-comic-accent)]/20 border border-[var(--theme-comic-accent)]/50 rounded-lg text-xs font-semibold text-[var(--theme-comic-accent)] hover:bg-[var(--theme-comic-accent)]/30 transition-colors"
          >
            Retry
          </button>
        )}
      </div>
    </div>
  )
}
