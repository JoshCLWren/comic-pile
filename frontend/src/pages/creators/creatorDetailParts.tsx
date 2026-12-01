import type { ReactNode } from 'react'
import { Link } from 'react-router-dom'
import CompactIssueCardTrigger from '../../components/CompactIssueCardTrigger'
import type { CreatorIssueRow } from '../../services/api-creators'
import type { IssueCard } from '../../services/issueCardsApi'
import { getApiErrorStatus } from '../../utils/apiError'
import { threadIssueRoutePath } from '../../utils/threadRoutes'

export function formatRatingDate(value: string | null): string | null {
  if (!value) return null
  const parsed = new Date(value)
  if (Number.isNaN(parsed.getTime())) return value
  return new Intl.DateTimeFormat(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  }).format(parsed)
}

export function formatBucketRating(value: number): string {
  return Number.isInteger(value * 2) ? value.toFixed(1) : value.toFixed(2)
}

/** Personal rating value: a reader's own score, never public reputation. */
export function RatingValue({ value, label }: { value: number; label: string }) {
  return (
    <span
      className="font-bold"
      style={{ color: 'var(--theme-personal-accent)' }}
      aria-label={label}
    >
      {value.toFixed(1)}★
    </span>
  )
}

export function IssueRow({
  row,
  showRating,
  card,
  status,
}: {
  row: CreatorIssueRow
  showRating: boolean
  card?: IssueCard | null
  status?: 'read' | 'unread'
}) {
  const ratedAt = formatRatingDate(row.rating_timestamp)
  return (
    <li className="surface-panel min-w-0 rounded-xl border px-3 py-2" style={{ borderColor: 'var(--theme-border)' }}>
      <CompactIssueCardTrigger
        issueId={row.issue_id}
        threadTitle={row.thread_title}
        issueNumber={row.issue_number}
        status={status ?? (showRating ? 'read' : 'unread')}
        rating={row.effective_rating}
        card={card}
      />
      <div className="mt-1 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs" style={{ color: 'var(--theme-text-muted)' }}>
        {row.roles.length > 0 && <span className="break-words">{row.roles.join(', ')}</span>}
        {showRating && row.effective_rating != null && (
          <RatingValue value={row.effective_rating} label={`Rated ${row.effective_rating} out of 5`} />
        )}
        {ratedAt && <span>{ratedAt}</span>}
        <Link
          to={threadIssueRoutePath(row.thread_id, row.issue_id)}
          aria-label={`Open ${row.thread_title} #${row.issue_number} in its thread`}
          className="underline"
        >{row.thread_title} #{row.issue_number}</Link>
      </div>
    </li>
  )
}

export function SectionHeading({ id, children }: { id: string; children: ReactNode }) {
  return (
    <h2 id={id} className="text-base font-bold md:text-lg" style={{ color: 'var(--theme-text-primary)' }}>
      {children}
    </h2>
  )
}

/** Invalid-key, loading and failed-load states for the creator detail route. */
export function CreatorDetailStates({
  isValidKey,
  isPending,
  hasSummary,
  error,
  refetch,
}: {
  isValidKey: boolean
  isPending: boolean
  hasSummary: boolean
  error: unknown
  refetch: () => void
}) {
  if (!isValidKey) {
    return (
      <div className="mx-auto w-full max-w-5xl px-4 md:px-6">
        <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
          Creator
        </p>
        <h1 className="mt-1 text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
          Creator not found
        </h1>
        <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          This creator link is invalid. Creators without a stable identity are never linked.
        </p>
        <Link
          to="/"
          className="mt-4 inline-block rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
        >
          Back to Roll
        </Link>
      </div>
    )
  }

  if (isPending) {
    return (
      <div className="mx-auto w-full max-w-5xl px-4 md:px-6" aria-label="Loading creator details">
        <div className="h-4 w-24 animate-pulse rounded" style={{ backgroundColor: 'var(--theme-bg-panel)' }} />
        <div className="mt-2 h-8 w-2/3 animate-pulse rounded" style={{ backgroundColor: 'var(--theme-bg-panel)' }} />
        <div className="mt-4 h-28 animate-pulse rounded-xl" style={{ backgroundColor: 'var(--theme-bg-panel)' }} />
      </div>
    )
  }

  if (!hasSummary) {
    const notFound = getApiErrorStatus(error) === 404
    return (
      <div className="mx-auto w-full max-w-5xl px-4 md:px-6">
        <p className="text-[10px] font-black uppercase tracking-[0.18em]" style={{ color: 'var(--theme-text-dim)' }}>
          Creator
        </p>
        <h1 className="mt-1 text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
          {notFound ? 'Creator not found' : 'Could not load creator'}
        </h1>
        <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
          {notFound
            ? 'This creator is not in your library.'
            : 'The creator page failed to load. Your data is unchanged.'}
        </p>
        {!notFound && (
          <button
            type="button"
            onClick={refetch}
            className="mt-4 min-h-11 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
          >
            Try again
          </button>
        )}
        <div className="mt-2">
          <Link
            to="/"
            className="rounded-lg text-sm font-bold underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            style={{ color: 'var(--theme-text-muted)' }}
          >
            Back to Roll
          </Link>
        </div>
      </div>
    )
  }

  return null
}
