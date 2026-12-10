import type { SeriesMappingCommitResponse } from '../services/api-series-mapping'

/**
 * Safe, reader-facing explanations for per-row outcomes (#6346). A partial
 * commit always names what happened to each group instead of collapsing a
 * mixed result into a generic failure or "nothing changed".
 */
type CoverReasonCode =
  | 'provider_not_configured'
  | 'provider_has_no_artwork'
  | 'cover_hydration_limit'
  | 'hydration_timeout'

const COVER_REASON_LABEL: Record<CoverReasonCode, string> = {
  provider_not_configured: 'ComicVine is not configured here',
  provider_has_no_artwork: 'ComicVine has no usable cover',
  cover_hydration_limit: 'the bounded cover lookup stopped before this issue',
  hydration_timeout: 'the cover lookup timed out before it finished',
}

type RefusedReasonCode =
  | 'row_not_approvable'
  | 'row_identity_changed'
  | 'confirmed_mapping_conflict'
  | 'duplicate_identity'
  | 'provider_mismatch'
  | 'row_not_applicable'

const REFUSED_REASON_LABEL: Record<RefusedReasonCode, string> = {
  row_not_approvable: 'the row is no longer safe to approve',
  row_identity_changed: 'the provider identity changed after preview',
  confirmed_mapping_conflict: 'the issue already has a different confirmed mapping',
  duplicate_identity: 'two approved rows point at the same provider issue',
  provider_mismatch: 'the row belongs to a different provider',
  row_not_applicable: 'the issue is no longer available',
}

function uniqueReasonLabels(
  values: readonly (string | null | undefined)[],
  labels: Record<string, string>,
  fallback: string,
): string[] {
  const unique = new Set<string>()
  for (const value of values) {
    if (!value) continue
    unique.add(labels[value] ?? fallback)
  }
  return [...unique]
}

interface QueueMapSeriesOutcomeProps {
  result: SeriesMappingCommitResponse
  seriesName: string
  includesMetadataRefresh: boolean
}

/**
 * Truthful summary of one committed series-mapping plan.
 *
 * Separates rows that were newly saved, rows already linked and left
 * unchanged, rows still waiting for review, confirmed identities whose cover is
 * unresolved, and rows the server refused with a reason. A partial success
 * therefore never reads as a generic failure or as "nothing changed".
 */
export default function QueueMapSeriesOutcome({
  result,
  seriesName,
  includesMetadataRefresh,
}: QueueMapSeriesOutcomeProps) {
  // `confirmed_issue_ids` contains every applied row, including rows the
  // preview classified `already_confirmed`; those are reported separately as
  // unchanged, so `saved` must exclude them or one row is counted twice.
  const saved = result.confirmed_issue_ids.filter(
    (id) => !result.already_confirmed_issue_ids.includes(id),
  ).length
  const unchanged = result.already_confirmed_issue_ids.length
  const review = result.needs_review_issue_ids.length
  const refused = result.refused_rows ?? []
  const withoutCover = (result.cover_outcomes ?? []).filter(
    (outcome) => outcome.status === 'unresolved',
  )
  const coverReasons = uniqueReasonLabels(
    withoutCover.map((outcome) => outcome.reason_code),
    COVER_REASON_LABEL,
    'the provider returned no usable cover',
  )
  const refusedReasons = uniqueReasonLabels(
    refused.map((row) => row.reason_code),
    REFUSED_REASON_LABEL,
    'the row could not be applied',
  )
  const conflictCount = refused.filter((row) => row.reason_code === 'confirmed_mapping_conflict').length
  const otherRefusedCount = refused.length - conflictCount
  return (
    <p
      role="status"
      data-testid="queue-map-series-outcome"
      className="rounded-lg border border-[var(--theme-primary-action)]/40 bg-[var(--theme-bg-panel)]/40 p-3 text-sm text-[var(--theme-text-primary)]"
    >
      {saved} {saved === 1 ? 'issue' : 'issues'}{' '}
      {includesMetadataRefresh ? 'updated from' : 'mapped to'} {seriesName}.
      {unchanged > 0 && ` ${unchanged} unchanged (already linked).`}
      {review > 0 && ` ${review} unresolved/needs review.`}
      {conflictCount > 0 && ` ${conflictCount} conflict${conflictCount === 1 ? '' : 's'} (kept unchanged).`}
      {otherRefusedCount > 0 &&
        ` ${otherRefusedCount} not applied (${refusedReasons.filter((r) => r !== REFUSED_REASON_LABEL.confirmed_mapping_conflict).join('; ') || refusedReasons.join('; ')}).`}
      {withoutCover.length > 0 &&
        ` ${withoutCover.length} saved without a cover (${coverReasons.join('; ')}).`}
    </p>
  )
}
