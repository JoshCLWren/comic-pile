import type { DuplicateIssueEvidence } from '../../types'

/**
 * States only facts present in the detection/preview read model: the stored
 * read timestamp, genuine versus synthetic read events, and any existing merge
 * marker. The preview action list remains the authority on what will be
 * written; this component never promises a consequence the backend did not
 * return (issue #6037).
 */
export default function ReadMarkerConsequences({
  evidence,
  role,
}: {
  evidence: DuplicateIssueEvidence
  role: 'canonical' | 'candidate'
}) {
  const genuineReads = evidence.read_events.filter((event) => !event.is_synthetic)
  const syntheticReads = evidence.read_events.length - genuineReads.length

  return (
    <div className="mt-3 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] p-3">
      <p className="text-[10px] font-black uppercase tracking-[0.2em] text-[var(--theme-comic-accent)]">
        Read marker consequences
      </p>
      <ul className="mt-2 space-y-1 text-xs text-[var(--theme-text-muted)]">
        <li>
          Stored read marker:{' '}
          <span className="font-semibold text-[var(--theme-text-primary)]">
            {evidence.read_at ?? 'not marked'}
          </span>
        </li>
        <li>
          Genuine read events:{' '}
          <span className="font-semibold text-[var(--theme-text-primary)]">{genuineReads.length}</span>
          {' '}({role === 'canonical' ? 'retained on the canonical issue' : 'candidate side'})
        </li>
        <li>
          Synthetic placeholder reads:{' '}
          <span className="font-semibold text-[var(--theme-text-primary)]">{syntheticReads}</span>
        </li>
        {evidence.is_synthetic_placeholder_read && (
          <li className="text-[var(--theme-warning)]">
            Invalid synthetic placeholder read is excluded from the merge.
          </li>
        )}
        {evidence.merged_into_issue_id != null && (
          <li className="text-[var(--theme-comic-accent)]">
            Already merged into issue {evidence.merged_into_issue_id}.
          </li>
        )}
      </ul>
    </div>
  )
}
