import { Link } from 'react-router-dom'
import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import type { ActivityItem } from '../../services/api-activity'
import type { IssueCard } from '../../services/issueCardsApi'
import { activityLabel } from '../../utils/activityLabels'
import { formatTime } from '../../utils/dateFormat'

/**
 * Resolve a canonical owned issue id from the owner-scoped activity projection.
 *
 * Legacy events can carry only a thread title and issue number. Those hints are
 * never an owned identity, so they must not be promoted into a covered card or
 * a mapping target. A non-positive or non-integer placeholder is rejected too.
 */
export function canonicalActivityIssueId(id: number | null | undefined): number | null {
  return id != null && Number.isInteger(id) && id > 0 ? id : null
}

function formatDie(value: number | null | undefined): string | null {
  return value == null ? null : `d${value}`
}

/**
 * Die progression for one logical action. A snooze or rating that stepped the
 * ladder renders its full transition; a roll renders the die it was rolled on.
 */
function dieProgression(item: ActivityItem): string | null {
  const before = formatDie(item.die_before)
  const after = formatDie(item.die_after)
  if (before && after && before !== after) return `Die ${before} → ${after}`
  if (after) return `Die ${after}`
  if (before) return `Die ${before}`
  return null
}

function activityHeadline(item: ActivityItem): string {
  const rating = item.rating == null ? null : item.rating.toFixed(1)
  if (item.type === 'rate' && rating) return `Rated ${rating}`
  if (item.type === 'manual_die' && item.die_after != null) return `Set die to d${item.die_after}`
  if (item.type === 'reset_dice' && item.die_after != null) return `Reset die to d${item.die_after}`
  return activityLabel(item.type)
}

/** Subject line for one activity item: an owned series, with its issue. */
function ActivitySubject({ item }: { item: ActivityItem }) {
  // Legacy events can carry a series title without an owned thread identity.
  // Show that history as plain text — never as a fabricated series link.
  if (item.thread_id == null) {
    if (item.thread_title == null) return null
    return (
      <span className="text-[var(--theme-text-muted)]">
        {' · '}
        {item.thread_title}
        {item.issue_number ? ` #${item.issue_number}` : null}
      </span>
    )
  }
  const title = item.thread_title ?? 'Deleted series'
  return (
    <span className="text-[var(--theme-text-muted)]">
      {' · '}
      {item.thread_title ? (
        <Link
          to={`/thread/${item.thread_id}`}
          className="underline decoration-dotted underline-offset-2 hover:text-[var(--theme-text-primary)]"
        >
          {title}
        </Link>
      ) : (
        title
      )}
      {item.issue_number ? ` #${item.issue_number}` : null}
    </span>
  )
}

export interface ActivityDateGroup {
  key: string
  label: string
  items: ActivityItem[]
}

interface ActivityDay {
  key: string
  label: string
}

/** Reader-local calendar day of one event; invalid timestamps stay visible. */
function activityDay(timestamp: string): ActivityDay {
  const date = new Date(timestamp)
  if (Number.isNaN(date.getTime())) return { key: 'unknown', label: 'Date unavailable' }
  const key = `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`
  const label = new Intl.DateTimeFormat('en-US', {
    month: 'long',
    day: 'numeric',
    year: 'numeric',
  }).format(date)
  return { key, label }
}

/**
 * Group consecutive events by their real calendar day without re-sorting them.
 * The activity resource owns causal order (a snooze can precede the roll it
 * caused despite a slightly earlier durable timestamp), so grouping must never
 * reorder events or merge non-adjacent pages of the same date.
 */
export function groupActivityByDate(items: readonly ActivityItem[]): ActivityDateGroup[] {
  const groups: ActivityDateGroup[] = []
  for (const item of items) {
    const day = activityDay(item.timestamp)
    const last = groups[groups.length - 1]
    if (last && last.key === day.key) {
      last.items.push(item)
    } else {
      groups.push({ key: day.key, label: day.label, items: [item] })
    }
  }
  return groups
}

/** Personal half-point rating, kept distinct from public reputation. */
function PersonalRating({ rating }: { rating: number }) {
  return (
    <span
      className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-xs font-bold"
      style={{ color: 'var(--theme-personal-accent)' }}
      aria-label={`Your rating ${rating.toFixed(1)} out of 5`}
    >
      {rating.toFixed(1)}★
    </span>
  )
}

interface ActivityTimelineProps {
  activity: ActivityItem[]
  cardsByIssue: Map<number, IssueCard>
  restoringThreadId: number | null
  onRestoreUnread: (threadId: number) => void
}

/**
 * Chronological, date-grouped activity timeline.
 *
 * Each row keeps the exact owned issue identity and its shared covered action
 * entrance; events without an owned issue remain visible as plain text without
 * inventing a comic or mapping target. Artwork comes only from the single
 * bounded issue-card batch owned by the page — never a per-row request.
 */
export default function ActivityTimeline({
  activity,
  cardsByIssue,
  restoringThreadId,
  onRestoreUnread,
}: ActivityTimelineProps) {
  const groups = groupActivityByDate(activity)

  return (
    <div
      id="activity-list"
      className="space-y-6"
      role="list"
      aria-label="Activity history"
    >
      {groups.map((group) => (
        <section
          key={`${group.key}-${group.items[0].event_id}`}
          className="surface-panel rounded-xl border border-[var(--theme-border)]"
          aria-label={`Activity on ${group.label}`}
        >
          <h2 className="border-b border-[var(--theme-border)] px-3 py-2 text-xs font-bold uppercase tracking-wider text-[var(--theme-text-dim)] md:px-4">
            {group.label}
          </h2>
          <div className="divide-y divide-[var(--theme-border)]">
            {group.items.map((item) => {
              const progression = dieProgression(item)
              const canonicalIssueId = canonicalActivityIssueId(item.issue_id)
              return (
                <div
                  key={item.event_id}
                  role="listitem"
                  className="flex min-w-0 flex-wrap gap-3 px-3 py-4 md:gap-4 md:px-4"
                >
                  <div className="w-16 shrink-0 md:w-20">
                    <div className="text-xs font-bold leading-none text-[var(--theme-text-primary)]">
                      {formatTime(item.timestamp)}
                    </div>
                    <div className="mt-1 text-[10px] font-bold uppercase tracking-widest leading-none text-[var(--theme-text-dim)]">
                      {item.type.replace(/_/g, ' ')}
                    </div>
                    {item.session_id != null && (
                      <Link
                        to={`/sessions/${item.session_id}`}
                        className="mt-2 inline-block text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-muted)] underline decoration-dotted underline-offset-2 hover:text-[var(--theme-text-primary)]"
                      >
                        Session
                      </Link>
                    )}
                  </div>

                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
                      <p className="min-w-0 font-bold text-sm leading-tight text-[var(--theme-text-primary)]">
                        {activityHeadline(item)}
                        <ActivitySubject item={item} />
                      </p>
                      {item.rating != null && <PersonalRating rating={item.rating} />}
                    </div>

                    {progression && (
                      <p className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">
                        {progression}
                      </p>
                    )}

                    {canonicalIssueId != null && (
                      <div className="pt-1" data-testid="history-issue-actions">
                        <CompactIssueCardTrigger
                          issueId={canonicalIssueId}
                          threadTitle={item.thread_title ?? 'Deleted series'}
                          issueNumber={item.issue_number ?? cardsByIssue.get(canonicalIssueId)?.issue_number ?? '?'}
                          status={cardsByIssue.get(canonicalIssueId)?.status === 'read' ? 'read' : 'unread'}
                          card={cardsByIssue.get(canonicalIssueId) ?? null}
                          hideTitle
                        />
                      </div>
                    )}
                    {item.thread_id != null && (
                      <div className="flex flex-wrap gap-x-3 gap-y-1 pt-1">
                        <Link
                          to={`/thread/${item.thread_id}`}
                          className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)] hover:text-[var(--theme-text-primary)] underline"
                        >
                          Open series
                        </Link>
                        <button
                          type="button"
                          className="min-h-8 text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)] hover:text-[var(--theme-text-primary)] underline disabled:opacity-50"
                          disabled={restoringThreadId === item.thread_id}
                          onClick={() => onRestoreUnread(item.thread_id!)}
                        >
                          {restoringThreadId === item.thread_id ? 'Restoring…' : 'Restore unread'}
                        </button>
                      </div>
                    )}
                  </div>
                </div>
              )
            })}
          </div>
        </section>
      ))}
    </div>
  )
}
