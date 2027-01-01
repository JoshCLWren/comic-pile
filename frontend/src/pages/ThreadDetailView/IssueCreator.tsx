import type { ManualCreatorCredit } from '../../types'
import { getCreatorDisplayText } from '../../utils/creatorUtils'

/** One issue's creator line: its own credits, else the series' manual credits. */
export function IssueCreator({
  creators,
  fallbackCreators,
}: {
  creators: ManualCreatorCredit[]
  fallbackCreators: ManualCreatorCredit[]
}) {
  // Prefer the issue's own provider (ComicVine) creators so two issues in one
  // series can show different credits, even when the series carries manual
  // creator credits. The credits come from one bulk thread read
  // (`useThreadIssueCreators`), so expanding the issue list never fans out
  // into one provider-intelligence request per row; the series' manual
  // credits only fill issues without stored provider credits (#3461).
  const creatorsToShow = creators.length > 0 ? creators : fallbackCreators
  const displayText = getCreatorDisplayText(creatorsToShow)
  if (!displayText) return null
  return (
    <span className="block min-w-0 break-words text-xs text-[var(--theme-text-muted)]">
      by {displayText}
    </span>
  )
}
