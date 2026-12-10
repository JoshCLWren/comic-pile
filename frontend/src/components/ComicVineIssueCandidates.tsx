import type { ComicVineIssueCandidate } from '../services/api-comicvine'
import type { LoadPhase } from '../utils/latestRequest'
import ImageWithLoading from './ImageWithLoading'

interface ComicVineIssueCandidatesProps {
  candidates: ComicVineIssueCandidate[]
  /** Lifecycle phase of the issue request; only a settled `ready` phase explains a non-match. */
  phase: LoadPhase
  /** Local issue number being remapped, when the reader opened the dialog from one. */
  issueNumber: string | null
  /** Reader-facing label of that issue, including any provider-number variance. */
  targetIssueLabel: string
  onSelectIssue: (issue: ComicVineIssueCandidate) => void
}

/**
 * Provider issue choices inside one selected volume (issue #6348).
 *
 * A settled search that found no candidate explains the non-match and its next
 * steps — a different volume, a different name, a pasted issue URL, or mapping
 * by hand — instead of rendering an unexplained empty region. Selecting an issue
 * stays an explicit reader action: the list never preselects one, so an
 * ambiguous provider volume can never confirm an identity on its own.
 */
export default function ComicVineIssueCandidates({
  candidates,
  phase,
  issueNumber,
  targetIssueLabel,
  onSelectIssue,
}: ComicVineIssueCandidatesProps) {
  if (phase === 'loading') {
    return (
      <div className="flex justify-center py-8">
        <div className="w-5 h-5 border-2 border-[var(--theme-comic-accent)]/30 border-t-[var(--theme-comic-accent)] rounded-full animate-spin" />
      </div>
    )
  }
  if (candidates.length > 0) {
    return (
      <div className="space-y-2 max-h-96 overflow-y-auto overscroll-contain">
        {candidates.map((issue) => (
          <button
            key={issue.comicvine_issue_id}
            type="button"
            onClick={() => onSelectIssue(issue)}
            className="w-full text-left p-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition group"
          >
            <div className="flex items-center gap-3">
              {issue.image_url && (
                <ImageWithLoading
                  src={issue.image_url}
                  alt=""
                  className="w-8 h-11 object-cover rounded shrink-0"
                />
              )}
              <div className="min-w-0 flex-1">
                <p className="text-sm font-bold text-[var(--theme-text-primary)] group-hover:text-[var(--theme-comic-accent)] transition">
                  {issue.issue_number ? `#${issue.issue_number}` : 'Unknown'}
                  {issue.name && <span className="font-normal text-[var(--theme-text-primary)] ml-2">{issue.name}</span>}
                </p>
                {issue.cover_date && (
                  <p className="text-xs text-[var(--theme-text-muted)]">{issue.cover_date}</p>
                )}
              </div>
            </div>
          </button>
        ))}
      </div>
    )
  }
  if (phase === 'ready') {
    return (
      <div className="text-center py-4 space-y-2" data-testid="comicvine-no-issue-match">
        <p className="text-sm text-[var(--theme-text-muted)]">
          {issueNumber
            ? `No match for ${targetIssueLabel} in this series.`
            : 'No issues found in this series.'}
        </p>
        <p className="text-xs text-[var(--theme-text-dim)]">
          Next steps: try a different volume, search by a different name, paste a ComicVine issue URL, or map this issue manually.
        </p>
      </div>
    )
  }
  return null
}