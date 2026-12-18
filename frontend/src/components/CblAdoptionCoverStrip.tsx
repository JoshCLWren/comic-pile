import { useMemo, useState } from 'react'
import type { CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'

interface CblAdoptionCoverStripProps {
  entries: readonly CBLAdoptionPreviewEntry[]
}

/** Cover page size shared by the visible batch and the progressive reveal. */
const COVER_PAGE_SIZE = 6

/** Reader-facing read state carried by the real issue card projection. */
function statusLabel(status: string): string {
  return status === 'read' ? 'Read' : 'Unread'
}

/** Theme status role; the status text always carries the meaning too. */
function statusClass(status: string): string {
  return status === 'read'
    ? 'text-[var(--theme-success)]'
    : 'text-[var(--theme-text-muted)]'
}

/**
 * Cover-led source preview evidence. Only canonical issues already resolved by
 * the adoption preview are requested, in source order, with one bounded batch
 * for the visible cover page. Missing or unsafe art is omitted instead of
 * showing a placeholder, and long previews reveal more real covers in pages.
 */
export function CblAdoptionCoverStrip({ entries }: CblAdoptionCoverStripProps) {
  const issueIds = useMemo(
    () => [
      ...new Set(
        entries.flatMap((entry) => {
          const issueId = entry.canonical_issue_id ?? entry.resolved_issue_id
          return issueId != null && issueId > 0 ? [issueId] : []
        }),
      ),
    ],
    [entries],
  )
  const entriesKey = issueIds.join(',')
  const [paging, setPaging] = useState({ key: '', limit: COVER_PAGE_SIZE })
  const visibleLimit = paging.key === entriesKey ? paging.limit : COVER_PAGE_SIZE
  const visibleIssueIds = issueIds.slice(0, visibleLimit)
  const cards = useIssueCards(visibleIssueIds)
  const cardsByIssue = useMemo(() => indexIssueCards(cards.data), [cards.data])
  const visibleCovers = visibleIssueIds.flatMap((issueId) => {
    const card = cardsByIssue.get(issueId)
    if (!card) return []
    const src = coverUrlForDisplay(card.cover_image_url, 'compact')
    return src ? [{ card, src }] : []
  })

  const hasMoreCovers = visibleLimit < issueIds.length
  // Keep the strip and its pager reachable when this page has no renderable
  // art, so later pages with real safe covers are not hidden behind null. Do
  // not unmount it while an expanded page is still resolving previous cards.
  const isResolvingExpandedPage = cards.isFetching && cards.data !== undefined
  if (visibleCovers.length === 0 && !hasMoreCovers && !isResolvingExpandedPage) return null

  return (
    <div className="space-y-2" data-testid="cbl-adoption-cover-strip">
      <p className="text-base font-bold text-[var(--theme-text-primary)]">
        Source covers
      </p>
      {visibleCovers.length > 0 && (
        <ul
          aria-label="Covers from matched source issues"
          className="flex flex-wrap items-end gap-1.5"
          data-testid="reading-list-cover-strip"
        >
          {visibleCovers.map(({ card, src }) => (
            <li key={card.issue_id} className="w-16 space-y-1">
              <div className="overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]">
                <ImageWithLoading
                  src={src}
                  alt={`Cover for ${card.thread_title} #${card.issue_number}`}
                  width={44}
                  height={66}
                  loading="lazy"
                  className="h-[66px] w-11 object-cover"
                />
              </div>
              <p className={`text-xs font-bold ${statusClass(card.status)}`}>
                {statusLabel(card.status)}
              </p>
            </li>
          ))}
        </ul>
      )}
      {hasMoreCovers && (
        <button
          type="button"
          onClick={() => setPaging({ key: entriesKey, limit: visibleLimit + COVER_PAGE_SIZE })}
          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
        >
          Show more covers ({visibleCovers.length} covers shown, {issueIds.length} matched issues)
        </button>
      )}
      <p className="text-xs text-[var(--theme-text-muted)]">
        Artwork comes from matched issues in your collection; unresolved source rows have no cover.
      </p>
    </div>
  )
}
