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

interface QueueMapSeriesMappingRowProps {
  row: SeriesMappingPreviewRow
  /** Only a safe exact match is selectable; review-needed rows stay read-only. */
  isApprovable: boolean
  /** Whether the reader's explicit selection currently includes this row. */
  selected: boolean
  /** After a commit the rows are a record, not a form. */
  commitIsSuccess: boolean
  onToggle: (rowId: string, checked: boolean) => void
}

/**
 * One owned issue in a series-mapping preview (issue #6348).
 *
 * A row the server could not resolve carries its own human-readable reason, so
 * the reader sees why it was left alone without digging into a generic summary.
 * Nothing here confirms an ambiguous row: the checkbox only exists for a safe
 * exact match, and confirming remains an explicit reader action.
 */
export default function QueueMapSeriesMappingRow({
  row,
  isApprovable,
  selected,
  commitIsSuccess,
  onToggle,
}: QueueMapSeriesMappingRowProps) {
  const checkboxId = `queue-map-series-${row.row_id}`
  const selectable = isApprovable && !commitIsSuccess
  const showReason =
    !commitIsSuccess &&
    row.reason &&
    row.classification !== 'safe_exact_match' &&
    row.classification !== 'already_confirmed'
  return (
    <li
      key={row.row_id}
      data-testid="queue-map-series-row"
      data-classification={row.classification}
      className="rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 p-3"
    >
      <div className="flex items-center gap-3">
        {selectable ? (
          <input
            id={checkboxId}
            type="checkbox"
            className="h-5 w-5 shrink-0 accent-[var(--theme-warning)]"
            checked={selected}
            onChange={(event) => onToggle(row.row_id, event.target.checked)}
          />
        ) : (
          <span aria-hidden="true" className="h-5 w-5 shrink-0" />
        )}
        <label
          htmlFor={selectable ? checkboxId : undefined}
          className="min-w-0 flex-1 text-sm text-[var(--theme-text-primary)]"
        >
          <span className="font-bold">{issueNumberLabel(row)}</span>
          {row.title ? <span className="text-[var(--theme-text-muted)]"> {row.title}</span> : null}
        </label>
        <span
          className={`shrink-0 rounded-full border px-2 py-0.5 text-[11px] font-semibold ${STATUS_ACCENT_CLASS[row.classification]}`}
        >
          {row.metadata_refresh_required ? 'Missing details' : STATUS_LABEL[row.classification]}
        </span>
      </div>
      {showReason && (
        <p className="mt-2 pl-8 text-xs text-[var(--theme-text-muted)]" data-testid="queue-map-series-row-reason">
          {row.reason}
        </p>
      )}
    </li>
  )
}