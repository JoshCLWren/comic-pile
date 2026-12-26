import { Link } from 'react-router-dom'
import type { IssueCard } from '../../services/issueCardsApi'
import type { ReadingListReader as ReadingListView } from '../../services/api-custom-cbl'
import { ownedListTitle } from '../../utils/cblSourceDisplay'
import { ReadingListCoverStrip } from './ReadingListCoverStrip'

interface ReadingListHeroProps {
  view: ReadingListView
  cardsByIssue: ReadonlyMap<number, IssueCard>
  /** Total saved entries including skipped ones. */
  totalEntryCount?: number
  /**
   * Unread entries the caller omits from `view.entries` because they are
   * skipped. A list with hidden skipped unread entries is not complete
   * even when every active entry is read. Derived from the view itself
   * when the caller passes the unfiltered entries.
   */
  skippedUnreadCount?: number
}

/**
 * The canonical list's Night Shift status header. Every value comes from the
 * reader read model: availability is never inferred from display position, so
 * a blocked strict entry is not advertised as the next required issue.
 */
export function ReadingListHero({ view, cardsByIssue, totalEntryCount, skippedUnreadCount }: ReadingListHeroProps) {
  const { title, context } = ownedListTitle(view)
  const entries = view.entries ?? []
  const active = entries.filter((entry) => !entry.skipped)
  const savedTotal = totalEntryCount ?? entries.length
  const skippedUnread = skippedUnreadCount ??
    entries.filter((entry) => entry.skipped && entry.status !== 'read').length
  const readCount = active.filter((entry) => entry.status === 'read').length
  const available = entries.filter(
    (entry) => entry.availability === 'available' && entry.status !== 'read' && !entry.skipped,
  )
  const blocked = entries.find((entry) => entry.availability === 'blocked' && !entry.skipped)
  const isEmpty = entries.length === 0
  const activeComplete = !isEmpty && active.length > 0 && readCount === active.length
  const isComplete = activeComplete && skippedUnread === 0
  const modeLabel = view.mode === 'strict' ? 'Strict order' : view.mode === 'unordered' ? 'Any order' : 'Loose order'
  const percent = active.length === 0 ? 0 : Math.round((readCount / active.length) * 100)
  const next = view.mode === 'strict' ? available[0] ?? null : null
  const eligibleNow = view.mode === 'strict' ? [] : available
  const firstBlockedReason = blocked?.explanation?.blocking_reasons?.[0]

  return (
    <section
      aria-labelledby="reading-list-hero-heading"
      className="surface-panel rounded-2xl p-4 md:p-6"
      data-testid="reading-list-night-shift-hero"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <p className="text-sm font-bold text-[var(--theme-text-muted)]">
            Reading List progress
          </p>
          <h5 id="reading-list-hero-heading" className="mt-1 text-xl font-black text-[var(--theme-text-primary)]">
            {title}
          </h5>
          {context && <p className="mt-1 text-xs text-[var(--theme-text-muted)]">{context}</p>}
        </div>
        <span className="rounded-full border border-[var(--theme-continuity-accent)] px-3 py-1 text-xs font-bold text-[var(--theme-continuity-accent)]">
          {modeLabel}
        </span>
      </div>

      <div className="mt-4 flex flex-wrap items-center gap-3">
        <div
          role="progressbar"
          aria-label={`${title} progress`}
          aria-valuemin={0}
          aria-valuemax={active.length}
          aria-valuenow={readCount}
          className="h-2 min-w-40 flex-1 overflow-hidden rounded-full bg-[var(--theme-bg-hover)]"
        >
          <div
            className="h-full rounded-full bg-[var(--theme-continuity-accent)]"
            style={{ width: `${percent}%` }}
          />
        </div>
        <p className="text-sm font-bold text-[var(--theme-text-primary)]">
          {readCount} / {active.length} read
        </p>
      </div>

      {isEmpty && savedTotal > 0 && (
        <p className="mt-4 text-sm text-[var(--theme-text-muted)]">
          All {savedTotal} saved entries are skipped in this list. Restore them from the list editor to keep reading.
        </p>
      )}
      {isEmpty && savedTotal === 0 && (
        <p className="mt-4 text-sm text-[var(--theme-text-muted)]">
          This list is empty. Add issues below to start a reading order.
        </p>
      )}

      {isComplete && (
        <p className="mt-4 text-sm font-bold text-[var(--theme-success)]">
          Complete — every issue in this list is read.
        </p>
      )}

      {activeComplete && skippedUnread > 0 && (
        <p className="mt-4 text-sm text-[var(--theme-text-muted)]">
          All active issues are read, but {skippedUnread} skipped{' '}
          {skippedUnread === 1 ? 'entry remains' : 'entries remain'} unread and hidden.
        </p>
      )}

      {next && (
        <div
          aria-current="step"
          className="mt-4 flex flex-wrap items-center gap-3 rounded-xl border border-[var(--theme-continuity-accent)] bg-[var(--theme-bg-hover)] p-3"
          data-testid="reading-list-next-required"
        >
          <ReadingListCoverStrip
            issueIds={[next.issue_id]}
            cardsByIssue={cardsByIssue}
            label={`Cover for ${next.series_name} #${next.issue_number}`}
            altPrefix="Next required cover for"
            max={1}
          />
          <div className="min-w-0 flex-1">
            <p className="text-[11px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
              Next required issue
            </p>
            <Link
              to={`/thread/${next.thread_id}?issue=${next.issue_id}#issue-${next.issue_id}`}
              className="text-base font-bold text-[var(--theme-text-primary)] underline decoration-[var(--theme-continuity-accent)] underline-offset-4"
            >
              Read {next.series_name} #{next.issue_number}
            </Link>
          </div>
        </div>
      )}

      {eligibleNow.length > 0 && (
        <div className="mt-4" data-testid="reading-list-loose-eligible">
          <p className="text-[11px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
            Can be read now ({eligibleNow.length})
          </p>
          <ul className="mt-2 flex flex-wrap gap-2">
            {eligibleNow.map((entry) => (
              <li key={entry.id}>
                <Link
                  to={`/thread/${entry.thread_id}?issue=${entry.issue_id}#issue-${entry.issue_id}`}
                  className="min-h-10 inline-flex items-center rounded-xl border border-[var(--theme-continuity-accent)] px-3 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
                >
                  Read {entry.series_name} #{entry.issue_number}
                </Link>
              </li>
            ))}
          </ul>
        </div>
      )}

      {!isEmpty && !isComplete && available.length === 0 && blocked && (
        <div className="mt-4 rounded-xl border border-[var(--theme-border)] p-3" data-testid="reading-list-no-eligible">
          <p className="text-sm font-bold text-[var(--theme-text-primary)]">
            No comic can be read right now.
          </p>
          <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
            {firstBlockedReason ?? 'Earlier required issues or holds are still open.'}
          </p>
          <Link
            to={`/thread/${blocked.thread_id}?issue=${blocked.issue_id}#issue-${blocked.issue_id}`}
            className="mt-2 inline-flex min-h-10 items-center text-sm font-bold text-[var(--theme-continuity-accent)] underline"
          >
            Review {blocked.series_name} #{blocked.issue_number}
          </Link>
        </div>
      )}
    </section>
  )
}
