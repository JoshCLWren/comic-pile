import type {
  SeriesMappingClassification,
  SeriesMappingPreviewRow,
} from '../services/api-series-mapping'

const STATUS_LABEL: Record<SeriesMappingClassification, string> = {
  already_confirmed: 'Linked',
  safe_exact_match: 'Exact match',
  needs_review_ambiguous: 'Needs review',
  needs_review_conflict: 'Conflict',
  unresolved: 'No match',
  excluded_special: 'Special',
}

const STATUS_ACCENT_CLASS: Record<SeriesMappingClassification, string> = {
  already_confirmed: 'border-[var(--theme-border)] text-[var(--theme-text-muted)]',
  safe_exact_match: 'border-[var(--theme-comic-accent)]/40 text-[var(--theme-comic-accent)]',
  needs_review_ambiguous: 'border-[var(--theme-warning)]/40 text-[var(--theme-warning)]',
  needs_review_conflict: 'border-[var(--theme-danger)]/40 text-[var(--theme-danger)]',
  unresolved: 'border-[var(--theme-border)] text-[var(--theme-text-dim)]',
  excluded_special: 'border-[var(--theme-border)] text-[var(--theme-text-dim)]',
}

function issueNumberLabel(row: SeriesMappingPreviewRow): string {
  return row.issue_number ? `#${row.issue_number}` : 'Unnumbered'
}

interface QueueMapSeriesPreviewRowsProps {
  /** Owned rows of the current preview, in preview order. */
  ownedRows: readonly SeriesMappingPreviewRow[]
  /** Rows the commit endpoint will accept an approval for. */
  approvableRows: readonly SeriesMappingPreviewRow[]
  /** Row ids the reader has approved, derived from explicit selections. */
  selectedRowIds: readonly string[]
  /** A committed preview no longer offers row checkboxes. */
  commitSucceeded: boolean
  /** Record one reader decision for a row. */
  onToggle: (rowId: string, checked: boolean) => void
}

/**
 * The reviewable issue rows of a series-mapping preview.
 *
 * Only approvable rows get a checkbox; every owned row stays visible with its
 * classification so review-needed rows are still explained (#2722). The
 * checkbox reflects the resolved selection rather than the preview default,
 * which is what lets a reader opt in a row the preview left unselected
 * (#6563).
 */
export default function QueueMapSeriesPreviewRows({
  ownedRows,
  approvableRows,
  selectedRowIds,
  commitSucceeded,
  onToggle,
}: QueueMapSeriesPreviewRowsProps) {
  const approvableRowIds = new Set(approvableRows.map((row) => row.row_id))
  return (
    <ul className="space-y-2 max-h-72 overflow-y-auto overscroll-contain">
      {ownedRows.map((row) => {
        const isApprovable = approvableRowIds.has(row.row_id)
        const checkboxId = `queue-map-series-${row.row_id}`
        return (
          <li
            key={row.row_id}
            data-testid="queue-map-series-row"
            data-classification={row.classification}
            className="flex items-center gap-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 p-3"
          >
            {isApprovable && !commitSucceeded ? (
              <input
                id={checkboxId}
                type="checkbox"
                className="h-5 w-5 shrink-0 accent-[var(--theme-warning)]"
                checked={selectedRowIds.includes(row.row_id)}
                onChange={(event) => onToggle(row.row_id, event.target.checked)}
              />
            ) : (
              <span aria-hidden="true" className="h-5 w-5 shrink-0" />
            )}
            <label
              htmlFor={isApprovable && !commitSucceeded ? checkboxId : undefined}
              className="min-w-0 flex-1 text-sm text-[var(--theme-text-primary)]"
            >
              <span className="font-bold">{issueNumberLabel(row)}</span>
              {row.title ? <span className="text-[var(--theme-text-muted)]"> {row.title}</span> : null}
            </label>
            <span
              className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-black uppercase tracking-wider ${STATUS_ACCENT_CLASS[row.classification]}`}
            >
              {row.metadata_refresh_required ? 'Missing details' : STATUS_LABEL[row.classification]}
            </span>
          </li>
        )
      })}
    </ul>
  )
}
