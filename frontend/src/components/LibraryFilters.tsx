import type { LibraryFacetsResponse } from '../services/api-library-search'
import {
  facetParam,
  groupLabel,
  isSelected,
  type LibrarySelection,
} from './librarySearchPanelState'

/**
 * The filter column of the owned Library search panel (#5959, extracted for
 * #6691). Metadata facets and the reader's editable tags stay separate groups;
 * an unknown future facet kind remains visible but read-only because only the
 * known kinds have a filter parameter.
 */
export default function LibraryFilters({
  groups,
  selection,
  activeCount,
  onToggle,
  onClear,
}: {
  groups: LibraryFacetsResponse['groups']
  selection: LibrarySelection
  activeCount: number
  onToggle: (param: keyof LibrarySelection, value: string) => void
  onClear: () => void
}) {
  return (
    <div className="min-w-0 space-y-4 lg:col-span-2" data-testid="library-search-filters">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-2">
        <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Filters</h2>
        {activeCount > 0 && (
          <div className="flex items-center gap-2">
            <span
              className="text-xs font-semibold text-[var(--theme-text-muted)]"
              data-testid="library-search-active-count"
            >
              {activeCount} active
            </span>
            <button
              type="button"
              onClick={onClear}
              className="min-h-10 rounded-lg px-2 text-sm font-bold text-[var(--theme-primary-action)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              data-testid="library-search-clear"
            >
              Clear
            </button>
          </div>
        )}
      </div>

      {groups.map((group) => (
        <div key={group.kind} className="min-w-0 space-y-2">
          <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">
            {groupLabel(group.kind)}
          </h3>
          {group.values.length === 0 ? (
            <p className="text-sm text-[var(--theme-text-muted)]">
              No {groupLabel(group.kind).toLowerCase()} in your library yet.
            </p>
          ) : (
            <ul className="flex flex-wrap gap-2">
              {group.values.map((value) => {
                const param = facetParam(group.kind)
                const selected = param ? isSelected(selection[param], value.value) : false
                const label = (
                  <>
                    {value.name} <span className="opacity-70">({value.count})</span>
                  </>
                )
                return (
                  <li key={`${value.kind}:${value.value}`}>
                    {param ? (
                      <button
                        type="button"
                        onClick={() => onToggle(param, value.value)}
                        aria-pressed={selected}
                        className={`min-h-10 px-3 rounded-full border text-sm font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
                          selected
                            ? 'border-[var(--theme-primary-action)] bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)]'
                            : 'border-[var(--theme-border)] text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]'
                        }`}
                      >
                        {label}
                      </button>
                    ) : (
                      <span className="inline-flex min-h-10 items-center rounded-full border border-[var(--theme-border)] px-3 text-sm font-semibold text-[var(--theme-text-muted)]">
                        {label}
                      </span>
                    )}
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      ))}
    </div>
  )
}
