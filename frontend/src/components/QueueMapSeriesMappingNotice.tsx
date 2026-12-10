import type { SeriesMappingPreviewCounts } from '../services/api-series-mapping'

interface QueueMapSeriesMappingNoticeProps {
  counts: SeriesMappingPreviewCounts
  /** How many rows this preview can safely propose; zero explains the whole plan. */
  approvableCount: number
  /** After a successful commit the outcome summary replaces these explanations. */
  commitIsSuccess: boolean
}

/**
 * Why a series-mapping preview has nothing safe to approve, or only part of the
 * thread (issue #6348).
 *
 * Both states name their counts — unresolved, ambiguous and conflict rows are
 * never folded into a generic "no matches" — and both carry the next steps:
 * choose a different volume, search a different name, paste a ComicVine URL, or
 * map the issue manually. An outage-shaped scope is reported elsewhere, so this
 * notice never mistakes a provider failure for a mismatch.
 */
export default function QueueMapSeriesMappingNotice({
  counts,
  approvableCount,
  commitIsSuccess,
}: QueueMapSeriesMappingNoticeProps) {
  if (commitIsSuccess) return null
  const needsReview =
    counts.needs_review_ambiguous + counts.needs_review_conflict + counts.unresolved
  if (approvableCount === 0) {
    return (
      <div className="rounded-lg bg-[var(--theme-bg-panel)]/40 border border-[var(--theme-border)]/50 p-3 text-sm text-[var(--theme-text-muted)] space-y-2">
        <p>
          {counts.already_confirmed > 0
            ? `${counts.already_confirmed} ${counts.already_confirmed === 1 ? 'issue already links' : 'issues already link'} to this volume. ${needsReview} ${needsReview === 1 ? 'row needs' : 'rows need'} review.`
            : `No safe exact matches for your issues in this volume (${counts.unresolved} unresolved, ${counts.needs_review_ambiguous} ambiguous, ${counts.needs_review_conflict} conflict).`}
        </p>
        <p className="text-xs text-[var(--theme-text-dim)]" data-testid="queue-map-series-next-steps">
          Next steps: choose a different volume, search by a different name, paste a ComicVine volume/issue URL, or map the issue manually.
        </p>
      </div>
    )
  }
  if (needsReview > 0) {
    return (
      <p
        className="text-xs text-[var(--theme-text-dim)]"
        data-testid="queue-map-series-partial-next-steps"
      >
        Partial match: {counts.unresolved} unresolved, {counts.needs_review_ambiguous} ambiguous,{' '}
        {counts.needs_review_conflict} conflict. Next steps: map selected exact matches now, then
        search a different name, paste a ComicVine URL, or map remaining issues manually.
      </p>
    )
  }
  return null
}