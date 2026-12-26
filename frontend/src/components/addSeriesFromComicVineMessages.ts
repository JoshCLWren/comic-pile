import type { ComicVineImportSeriesResult } from '../services/api-comicvine'
import { formatIssueCount } from '../utils/formatIssueCount'

/** A completed import, whether the client heard the response or recovered it. */
export interface ImportOutcome {
  threadId: number
  seriesName: string
  /** Issues now tracked by the series, or null when the server did not say. */
  issuesAdopted: number | null
  /** False when the add reused an existing series instead of creating one. */
  threadCreated: boolean
}

/**
 * Describe a completed import.
 *
 * A recovered import learned its issue count from the status endpoint, which
 * reports the server's tracked count rather than how many rows this particular
 * request adopted, so a null count drops the parenthetical instead of
 * inventing "0 issues".
 *
 * `result` is the import response, which only a completed import has. A
 * zero-adopted retry against an existing series is only genuinely "already up
 * to date" when every issue was reused; the per-issue outcomes say whether
 * conflicts or failures left issues still missing, and claiming completeness
 * over those would send the user away from work that is not done (#3854).
 */
export function importSuccessMessage(
  { seriesName, issuesAdopted, threadCreated }: ImportOutcome,
  result?: ComicVineImportSeriesResult,
): string {
  if (issuesAdopted === null) {
    return `Added "${seriesName}" to ComicPile`
  }
  if (!threadCreated && issuesAdopted === 0) {
    // Zero adopted is not proof of completeness: a reused issue reports the
    // same count whether it was cleanly skipped, conflicted, or failed.
    if (result && result.issues_conflict > 0) {
      return `"${seriesName}" imported with ${result.issues_conflict} conflicts - check your queue for details`
    }
    const hasErrors = result?.issue_results?.some((issue) => issue.outcome === 'error') ?? false
    if (hasErrors) {
      return `"${seriesName}" imported but some issues couldn't be added - check your queue for details`
    }
    return `"${seriesName}" is already up to date`
  }
  return threadCreated
    ? `Added "${seriesName}" to ComicPile (${formatIssueCount(issuesAdopted)})`
    : `Added ${issuesAdopted} more ${issuesAdopted === 1 ? 'issue' : 'issues'} to "${seriesName}"`
}
