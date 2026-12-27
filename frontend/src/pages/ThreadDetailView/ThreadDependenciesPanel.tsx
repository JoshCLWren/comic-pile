import { Link } from 'react-router-dom'
import { ExclamationTriangleIcon, LockClosedIcon, LockOpenIcon } from '@heroicons/react/24/outline'
import type { useConnectedThreads } from '../../hooks/useReaderContext'
import type { useReadingBoundaries } from '../../hooks/useReadingBoundaries'
import type { Thread } from '../../types'

interface ThreadDependenciesPanelProps {
  thread: Thread
  connectedThreads: ReturnType<typeof useConnectedThreads>['connectedThreads']
  connectedPending: boolean
  connectedError: boolean
  boundaryQuery: ReturnType<typeof useReadingBoundaries>
}

/** The Dependencies panel: circular, incoming, and outgoing recorded prerequisites. */
export function ThreadDependenciesPanel({
  thread, connectedThreads, connectedPending, connectedError, boundaryQuery,
}: ThreadDependenciesPanelProps) {
  return (
    <div className="surface-panel p-3 md:p-4 space-y-2">
      <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Reading order links</h2>
      {connectedError && (
        <p className="text-xs text-[var(--theme-error)]" role="alert">Unable to load reading order links.</p>
      )}
      {!connectedError && connectedPending && (
        <p className="text-xs text-[var(--theme-text-dim)]">Loading reading order links…</p>
      )}
      {!connectedError && !connectedPending && connectedThreads.length === 0 && (
        <p className="text-xs text-[var(--theme-text-dim)]">No recorded reading order links</p>
      )}
      {!connectedError && !connectedPending && connectedThreads.length > 0 && (
        <div className="space-y-3">
          {(() => {
            // A circular connection shares a real dependency loop with
            // this series (#3239, #3596). Listing it under "Blocked by"
            // and "Blocking" simultaneously would present the impossible
            // reading order as if it were ordinary, so it is presented
            // once in its own region and excluded from both directional
            // lists.
            const circular = connectedThreads.filter((t) => t.is_circular)
            const oneWay = connectedThreads.filter((t) => !t.is_circular)
            const blockedBy = oneWay.filter((t) => t.connection_type.includes('blocked_by'))
            const blocking = oneWay.filter((t) => t.connection_type.includes('blocks'))

            return (
              <>
                {circular.length > 0 && (
                  <div className="space-y-1">
                    <h3 className="flex items-center gap-2 text-base font-bold text-[var(--theme-warning)]">
                      <ExclamationTriangleIcon className="h-4 w-4 shrink-0" aria-hidden="true" />
                      Circular reading order
                    </h3>
                    <p className="text-xs text-[var(--theme-text-muted)]">
                      These recorded reading order links point back to one another. Whether a comic
                      can be read now is explained above; recorded links alone do not mean
                      a comic is blocked.
                    </p>
                    {circular.map((t) => (
                      <Link
                        key={`circular-${t.thread_id}`}
                        to={`/thread/${t.thread_id}`}
                        className="flex items-center gap-2 p-2 rounded-lg border border-[var(--theme-warning)]/40 bg-[var(--theme-warning)]/10 hover:bg-[var(--theme-warning)]/20 transition-colors"
                        aria-label={`Open ${t.title} (circular reading order)`}
                      >
                        <ExclamationTriangleIcon className="h-4 w-4 shrink-0" aria-hidden="true" />
                        <span className="text-sm text-[var(--theme-warning)] truncate">
                          {t.title}{t.issue_number ? `: #${t.issue_number}` : ''}
                        </span>
                      </Link>
                    ))}
                  </div>
                )}

                <div className="space-y-1">
                  <h3 className="text-base font-bold text-[var(--theme-text-muted)]">Recorded: read before this series</h3>
                  {blockedBy.length === 0 && (() => {
                    const circularBlockers = circular.filter((t) => t.connection_type.includes('blocked_by'))
                    const readingBoundary = boundaryQuery.data?.threads[thread.id]
                    const blockedByReadingCycle =
                      readingBoundary?.state === 'blocked' &&
                      (readingBoundary.blockers ?? []).some((blocker) => blocker.kind === 'reading_cycle')
                    if (circularBlockers.length > 0 && blockedByReadingCycle) {
                      return (
                        <p className="text-xs text-[var(--theme-warning)]">
                          Blocked by the circular {circularBlockers.length === 1 ? 'reading order link' : 'reading order links'} listed above.
                        </p>
                      )
                    }
                    return <p className="text-xs text-[var(--theme-text-dim)]">Nothing recorded to read before this series</p>
                  })()}
                  {blockedBy.map((t) => (
                    <Link
                      key={`${t.dependency_id}-blocked-by`}
                      to={`/thread/${t.thread_id}`}
                      className="flex items-center gap-2 p-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] hover:bg-[var(--theme-bg-hover)] transition-colors"
                      aria-label={`Open ${t.title}`}
                    >
                      <LockClosedIcon className="h-4 w-4 shrink-0" aria-hidden="true" />
                      <span className="text-sm text-[var(--theme-text-primary)] truncate">
                        {t.title}{t.issue_number ? `: #${t.issue_number}` : ''}
                      </span>
                    </Link>
                  ))}
                </div>
                <div className="space-y-1">
                  <h3 className="text-base font-bold text-[var(--theme-text-muted)]">Recorded: read after this series</h3>
                  {blocking.length === 0 && <p className="text-xs text-[var(--theme-text-dim)]">Nothing recorded to read after this series</p>}
                  {blocking.map((t) => (
                    <Link
                      key={`${t.dependency_id}-blocking`}
                      to={`/thread/${t.thread_id}`}
                      className="flex items-center gap-2 p-2 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-hover)] hover:bg-[var(--theme-bg-hover)] transition-colors"
                      aria-label={`Open ${t.title}`}
                    >
                      <LockOpenIcon className="h-4 w-4 shrink-0" aria-hidden="true" />
                      <span className="text-sm text-[var(--theme-text-primary)] truncate">
                        {t.title}{t.issue_number ? `: #${t.issue_number}` : ''}
                      </span>
                    </Link>
                  ))}
                </div>
              </>
            )
          })()}
        </div>
      )}
    </div>
  )
}
