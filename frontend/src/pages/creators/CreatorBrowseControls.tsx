import type { CreatorListSort } from '../../hooks/useCreatorsList'

/** Two top-level modes: the plain directory and explainable taste discovery. */
export type CreatorsViewMode = 'browse' | 'discover'

/** Server-side browse orderings exposed by `GET /api/v2/creators`. */
export const SORT_OPTIONS: ReadonlyArray<{ value: CreatorListSort; label: string }> = [
  { value: 'name', label: 'Name (A to Z)' },
  { value: 'ratings_count', label: 'Most rated' },
  { value: 'average_rating', label: 'Highest average' },
]

/** Minimum rated-sample choices mapped to the server-side filter. */
export const MIN_RATINGS_OPTIONS: ReadonlyArray<{ value: number; label: string }> = [
  { value: 0, label: 'Any' },
  { value: 3, label: '3+' },
  { value: 5, label: '5+' },
  { value: 10, label: '10+' },
  { value: 25, label: '25+' },
]

export function isCreatorListSort(value: string): value is CreatorListSort {
  return SORT_OPTIONS.some((option) => option.value === value)
}

/** Pressed-button group; discovery keeps its own category tablist separate. */
export function ViewModeToggle({
  mode,
  onChange,
}: {
  mode: CreatorsViewMode
  onChange: (mode: CreatorsViewMode) => void
}) {
  const options: ReadonlyArray<{ value: CreatorsViewMode; label: string }> = [
    { value: 'browse', label: 'Browse' },
    { value: 'discover', label: 'Discover' },
  ]
  return (
    <div role="group" aria-label="Creators view mode" className="cover-wall-backing mt-3 inline-flex flex-wrap gap-2 p-1">
      {options.map((option) => {
        const isActive = option.value === mode
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={isActive}
            onClick={() => onChange(option.value)}
            className="min-h-10 rounded-full border px-4 py-2 text-sm font-semibold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            style={
              isActive
                ? {
                    borderColor: 'var(--theme-primary-action)',
                    backgroundColor: 'var(--theme-primary-action)',
                    color: 'var(--theme-primary-action-text)',
                  }
                : {
                    borderColor: 'var(--theme-border)',
                    color: 'var(--theme-text-muted)',
                  }
            }
          >
            {option.label}
          </button>
        )
      })}
    </div>
  )
}

/** Quiet bounded toolbar; every control maps to an existing server-side query. */
export function CreatorBrowseControls({
  search,
  sort,
  minRatings,
  onSearch,
  onSort,
  onMinRatings,
}: {
  search: string
  sort: CreatorListSort
  minRatings: number
  onSearch: (value: string) => void
  onSort: (value: CreatorListSort) => void
  onMinRatings: (value: number) => void
}) {
  return (
    <section
      aria-labelledby="creators-controls-heading"
      className="surface-panel mt-4 rounded-xl border p-3 md:p-4"
      style={{ borderColor: 'var(--theme-border)' }}
    >
      <h2 id="creators-controls-heading" className="sr-only">
        Browse your rated creators
      </h2>
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-[minmax(0,1fr)_auto_auto]">
        <div className="min-w-0">
          <label htmlFor="creators-search" className="text-xs font-semibold" style={{ color: 'var(--theme-text-muted)' }}>
            Search creators by name
          </label>
          <input
            id="creators-search"
            type="search"
            value={search}
            onChange={(event) => onSearch(event.target.value)}
            maxLength={100}
            className="form-control mt-1 w-full rounded-xl px-3 py-2.5 text-base md:text-sm"
          />
        </div>
        <div>
          <label htmlFor="creators-sort" className="text-xs font-semibold" style={{ color: 'var(--theme-text-muted)' }}>
            Sort
          </label>
          <select
            id="creators-sort"
            value={sort}
            onChange={(event) => {
              if (isCreatorListSort(event.target.value)) onSort(event.target.value)
            }}
            className="form-control mt-1 w-full rounded-xl px-3 py-2.5 text-base md:text-sm sm:w-auto"
          >
            {SORT_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>
        <div>
          <label htmlFor="creators-min-ratings" className="text-xs font-semibold" style={{ color: 'var(--theme-text-muted)' }}>
            Minimum rated
          </label>
          <select
            id="creators-min-ratings"
            value={minRatings}
            onChange={(event) => onMinRatings(Number(event.target.value))}
            className="form-control mt-1 w-full rounded-xl px-3 py-2.5 text-base md:text-sm sm:w-auto"
          >
            {MIN_RATINGS_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>
      </div>
    </section>
  )
}
