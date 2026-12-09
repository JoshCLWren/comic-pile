import { useMemo } from 'react'
import type { CBLAdoptionPreviewEntry } from '../services/api-cbl-sources'
import { useIssueCards, indexIssueCards } from '../hooks/useIssueCards'
import { ReadingListCoverStrip } from './readingLists/ReadingListCoverStrip'

interface CblAdoptionCoverStripProps {
  entries: readonly CBLAdoptionPreviewEntry[]
}

/**
 * Cover-led source preview evidence. Only canonical issues already resolved by
 * the adoption preview are requested, in one shared bounded card batch; source
 * rows without an owned match contribute no art and no request.
 */
export function CblAdoptionCoverStrip({ entries }: CblAdoptionCoverStripProps) {
  const issueIds = useMemo(
    () =>
      [
        ...new Set(
          entries.flatMap((entry) => {
            const issueId = entry.canonical_issue_id ?? entry.resolved_issue_id
            return issueId != null && issueId > 0 ? [issueId] : []
          }),
        ),
      ].sort((a, b) => a - b),
    [entries],
  )
  const cards = useIssueCards(issueIds)
  const cardsByIssue = useMemo(() => indexIssueCards(cards.data), [cards.data])
  const hasRealCover = useMemo(
    () => [...cardsByIssue.values()].some((card) => Boolean(card.cover_image_url)),
    [cardsByIssue],
  )

  if (!hasRealCover) return null

  return (
    <div className="space-y-2" data-testid="cbl-adoption-cover-strip">
      <p className="text-[11px] font-black uppercase tracking-wider text-[var(--theme-text-muted)]">
        Source covers
      </p>
      <ReadingListCoverStrip
        issueIds={issueIds}
        cardsByIssue={cardsByIssue}
        label="Covers from matched source issues"
        max={6}
      />
      <p className="text-xs text-[var(--theme-text-muted)]">
        Artwork comes from matched issues in your collection; unresolved source rows have no cover.
      </p>
    </div>
  )
}
