import type { ReactNode } from 'react'
import {
  type ActivityFilters,
  hasActiveActivityFilters,
  isInvertedDateRange,
} from '../utils/activityFilters'
import { ACTIVITY_TYPE_OPTIONS, activityLabel } from '../utils/activityLabels'

/**
 * One shared secondary action for History's recovery and reset controls.
 *
 * Uses the semantic hover/focus roles and a phone-friendly hit target instead
 * of a per-call-site button dialect.
 */
export function HistorySecondaryButton({
  onClick,
  children,
  disabled = false,
  className = '',
}: {
  onClick: () => void
  children: ReactNode
  disabled?: boolean
  className?: string
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={`min-h-11 rounded-lg border border-[var(--theme-border)] px-4 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50 ${className}`.trim()}
    >
      {children}
    </button>
  )
}

interface HistoryFiltersProps {
  /** Currently applied filter draft. */
  filters: ActivityFilters
  /** Called with the complete next filter state for each control change. */
  onChange: (next: ActivityFilters) => void
  /** Reset every filter to the unfiltered chronological stream. */
  onClear: () => void
}

/**
 * Server-driven History filters.
 *
 * Text, series, type and reader-local date controls all feed the same
 * `GET /api/v2/activity` query; the page never re-filters or re-sorts a page in
 * the browser, so the resource's causal order and cursor stay authoritative.
 * Controls use the surrounding panel/form vocabulary and keep labels visible
 * at phone widths.
 */
export default function HistoryFilters({ filters, onChange, onClear }: HistoryFiltersProps) {
  const active = hasActiveActivityFilters(filters)
  const invertedRange = isInvertedDateRange(filters)

  return (
    <section
      className="surface-panel rounded-xl border border-[var(--theme-border)] p-3 md:p-4 space-y-3"
      aria-label="Filter activity"
    >
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 lg:grid-cols-3">
        <div className="min-w-0 space-y-1">
          <label
            htmlFor="activity-search"
            className="block text-sm font-medium text-[var(--theme-text-primary)]"
          >
            Search activity
          </label>
          <input
            id="activity-search"
            type="search"
            maxLength={200}
            value={filters.q}
            placeholder="Series, issue or action"
            onChange={(event) => onChange({ ...filters, q: event.target.value })}
            className="form-control w-full min-w-0 rounded-xl px-3 py-2.5 text-base md:text-sm"
          />
        </div>
        <div className="min-w-0 space-y-1">
          <label
            htmlFor="activity-series"
            className="block text-sm font-medium text-[var(--theme-text-primary)]"
          >
            Series
          </label>
          <input
            id="activity-series"
            type="search"
            maxLength={200}
            value={filters.series}
            placeholder="Any series"
            onChange={(event) => onChange({ ...filters, series: event.target.value })}
            className="form-control w-full min-w-0 rounded-xl px-3 py-2.5 text-base md:text-sm"
          />
        </div>
        <div className="min-w-0 space-y-1">
          <label
            htmlFor="activity-type"
            className="block text-sm font-medium text-[var(--theme-text-primary)]"
          >
            Activity type
          </label>
          <select
            id="activity-type"
            value={filters.type}
            onChange={(event) => onChange({ ...filters, type: event.target.value })}
            className="form-control w-full min-w-0 rounded-xl px-3 py-2.5 text-base md:text-sm"
          >
            <option value="">All activity types</option>
            {ACTIVITY_TYPE_OPTIONS.map((type) => (
              <option key={type} value={type}>
                {activityLabel(type)}
              </option>
            ))}
          </select>
        </div>
        <div className="min-w-0 space-y-1">
          <label
            htmlFor="activity-date-from"
            className="block text-sm font-medium text-[var(--theme-text-primary)]"
          >
            From date
          </label>
          <input
            id="activity-date-from"
            type="date"
            value={filters.dateFrom}
            max={filters.dateTo || undefined}
            aria-invalid={invertedRange}
            aria-describedby={invertedRange ? 'activity-date-range-error' : undefined}
            onChange={(event) => onChange({ ...filters, dateFrom: event.target.value })}
            className="form-control w-full min-w-0 rounded-xl px-3 py-2.5 text-base md:text-sm"
          />
        </div>
        <div className="min-w-0 space-y-1">
          <label
            htmlFor="activity-date-to"
            className="block text-sm font-medium text-[var(--theme-text-primary)]"
          >
            To date
          </label>
          <input
            id="activity-date-to"
            type="date"
            value={filters.dateTo}
            min={filters.dateFrom || undefined}
            aria-invalid={invertedRange}
            aria-describedby={invertedRange ? 'activity-date-range-error' : undefined}
            onChange={(event) => onChange({ ...filters, dateTo: event.target.value })}
            className="form-control w-full min-w-0 rounded-xl px-3 py-2.5 text-base md:text-sm"
          />
        </div>
      </div>
      {invertedRange && (
        <p
          id="activity-date-range-error"
          role="alert"
          className="text-xs font-semibold text-[var(--theme-error)]"
        >
          From date must not be after To date.
        </p>
      )}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-xs text-[var(--theme-text-muted)]">
          Dates use your local calendar day. Filters combine and keep History in chronological order.
        </p>
        <HistorySecondaryButton onClick={onClear} disabled={!active}>
          Clear filters
        </HistorySecondaryButton>
      </div>
    </section>
  )
}
