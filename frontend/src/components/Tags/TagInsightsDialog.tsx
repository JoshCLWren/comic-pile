import { useState } from 'react'
import Modal from '../Modal'
import { useTagInsights } from '../../hooks/useTags'
import type { Tag, TagInsightsComic } from '../../services/api-tags'

/** Comics per page in the insights list. The API caps a page at 200. */
export const TAG_INSIGHTS_PAGE_SIZE = 50

function sourceLabel(source: string): string {
  switch (source) {
    case 'Issue':
      return 'direct'
    case 'Thread':
      return 'from series'
    case 'ReadingList':
      return 'from reading list'
    default:
      return source
  }
}

function sourceText(sources: string[]): string {
  const labels = sources.map(sourceLabel)
  return labels.length > 0 ? labels.join(' · ') : 'direct'
}

function formatStat(value: number | null | undefined): string {
  return value == null ? '—' : value.toFixed(2)
}

function formatComicRating(value: number | null): string {
  return value == null ? 'Not rated' : `${value.toFixed(1)} / 5`
}

function targetNoun(type: string, count: number): string {
  switch (type) {
    case 'Issue':
      return count === 1 ? 'issue' : 'issues'
    case 'Thread':
      return 'series'
    case 'ReadingList':
      return count === 1 ? 'reading list' : 'reading lists'
    default:
      return type.toLowerCase()
  }
}

function assignmentText(byType: Record<string, number>): string {
  const entries = Object.entries(byType).filter(([, count]) => count > 0)
  if (entries.length === 0) return 'not assigned anywhere yet'
  return entries
    .map(([type, count]) => `${count} ${targetNoun(type, count)}`)
    .join(', ')
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2.5 py-1.5">
      <dt className="text-[11px] font-semibold text-[var(--theme-text-muted)]">{label}</dt>
      <dd className="text-base font-black text-[var(--theme-text-primary)]">{value}</dd>
    </div>
  )
}

function ComicRow({ comic }: { comic: TagInsightsComic }) {
  const label = `${comic.thread_title} #${comic.issue_number}`
  return (
    <li className="flex min-w-0 flex-wrap items-center justify-between gap-2 rounded-lg border border-[var(--theme-border)] px-2.5 py-1.5">
      <div className="min-w-0">
        <p
          className="min-w-0 truncate text-sm font-bold text-[var(--theme-text-primary)]"
          title={label}
        >
          {label}
        </p>
        <p className="text-[11px] text-[var(--theme-text-muted)]">
          {comic.status === 'read' ? 'Read' : 'Unread'} · {sourceText(comic.sources)}
        </p>
      </div>
      <span
        className={`shrink-0 text-sm font-bold ${
          comic.rating == null
            ? 'text-[var(--theme-text-dim)]'
            : 'text-[var(--theme-personal-accent)]'
        }`}
      >
        {formatComicRating(comic.rating)}
      </span>
    </li>
  )
}

export interface TagInsightsDialogProps {
  tag: Tag
  onClose: () => void
}

/**
 * Metadata view for one tag, opened from a tag chip.
 *
 * It answers what the tag means across the reader's library: how many comics
 * carry it (directly or inherited), which ones, how they are rated on average
 * and at the extremes, and where the assignments themselves live. Mount it
 * with a `key` per tag so paging resets when the viewer opens another tag.
 */
export function TagInsightsDialog({ tag, onClose }: TagInsightsDialogProps) {
  // Cursors of the pages already opened: the last one is the current page.
  // The API pages by the last comic's sort key, so Previous goes back a step.
  const [cursors, setCursors] = useState<Array<string | null>>([null])
  const cursor = cursors[cursors.length - 1] ?? null
  const insights = useTagInsights(tag.id, TAG_INSIGHTS_PAGE_SIZE, cursor)
  const data = insights.data
  const identity = data?.tag ?? tag
  const pageStart = (cursors.length - 1) * TAG_INSIGHTS_PAGE_SIZE
  const from = data && data.comics.length > 0 ? pageStart + 1 : 0
  const to = data ? pageStart + data.comics.length : 0
  const nextCursor = data?.next_cursor ?? null

  return (
    <Modal
      isOpen
      onClose={onClose}
      title={`Tag · ${identity.name}`}
      size="large"
      data-testid="tag-insights-dialog"
    >
      <div className="flex flex-col gap-4 p-3 md:p-4">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span
            aria-hidden="true"
            className="inline-block h-3 w-3 shrink-0 rounded-full"
            style={{ backgroundColor: identity.color }}
          />
          <span className="text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">
            {identity.scope === 'global' ? 'Global tag' : 'Private tag'}
          </span>
        </div>

        {insights.isPending ? (
          <p className="text-sm text-[var(--theme-text-muted)]">Loading tag details…</p>
        ) : insights.isError || !data ? (
          <p className="text-sm text-[var(--theme-text-muted)]">
            Tag details could not be loaded.{' '}
            <button
              type="button"
              onClick={() => void insights.refetch()}
              className="underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Retry
            </button>
          </p>
        ) : (
          <>
            <dl className="grid grid-cols-2 gap-2 sm:grid-cols-3 md:grid-cols-4">
              <Stat label="Comics" value={String(data.comic_count)} />
              <Stat label="Read" value={String(data.read_comics)} />
              <Stat label="Unread" value={String(data.unread_comics)} />
              <Stat label="Rated" value={String(data.ratings.rated_comics)} />
              <Stat label="Average rating" value={formatStat(data.ratings.average)} />
              <Stat label="Median" value={formatStat(data.ratings.median)} />
              <Stat label="Highest" value={formatStat(data.ratings.maximum)} />
              <Stat label="Lowest" value={formatStat(data.ratings.minimum)} />
            </dl>

            <p className="text-xs text-[var(--theme-text-muted)]">
              Direct assignments: {assignmentText(data.assignments_by_target_type)}.
            </p>

            <section aria-label="Comics with this tag" className="min-w-0 space-y-2">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h4 className="text-base font-bold text-[var(--theme-text-primary)]">Comics</h4>
                <span className="text-xs text-[var(--theme-text-muted)]">
                  {data.comic_count === 0 ? 'None yet' : `${from}–${to} of ${data.comic_count}`}
                </span>
              </div>
              {data.comics.length === 0 ? (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  No comics in your library carry this tag yet.
                </p>
              ) : (
                <ul className="flex flex-col gap-1.5">
                  {data.comics.map((comic) => (
                    <ComicRow key={comic.issue_id} comic={comic} />
                  ))}
                </ul>
              )}
              {(cursors.length > 1 || data.has_more) && (
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => setCursors((opened) => (opened.length > 1 ? opened.slice(0, -1) : opened))}
                    disabled={cursors.length === 1}
                    className="action-quiet rounded-lg px-3 py-1.5 text-sm font-semibold disabled:opacity-40"
                  >
                    Previous
                  </button>
                  <button
                    type="button"
                    onClick={() => { if (nextCursor) setCursors((opened) => [...opened, nextCursor]) }}
                    disabled={!data.has_more || nextCursor == null}
                    className="action-quiet rounded-lg px-3 py-1.5 text-sm font-semibold disabled:opacity-40"
                  >
                    Next
                  </button>
                </div>
              )}
            </section>
          </>
        )}
      </div>
    </Modal>
  )
}
