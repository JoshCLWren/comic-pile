import { useState } from 'react'
import { useCreatorsList } from '../hooks/useCreatorsList'
import type { CreatorListSort } from '../hooks/useCreatorsList'
import { useDebounce } from '../hooks/useDebounce'
import { useCreatorTeamChemistry } from '../hooks/useCreatorTeamChemistry'
import { useCreatorDiscoveries } from '../hooks/useCreatorDiscoveries'
import CreatorTeamChemistrySection from '../components/CreatorTeamChemistrySection'
import CreatorDiscoverySection from '../components/CreatorDiscoverySection'
import {
  CreatorBrowseControls,
  ViewModeToggle,
  type CreatorsViewMode,
} from './creators/CreatorBrowseControls'
import CreatorDirectoryCard from './creators/CreatorDirectoryCard'
import { useCreatorSelection, MAX_COMPARISON_SELECTION } from './creators/CreatorSelection'

/** Quiet period before a typed name search becomes a new bounded query. */
const SEARCH_DEBOUNCE_MS = 300

export default function CreatorsPage() {
  const [search, setSearch] = useState<string>('')
  const [sort, setSort] = useState<CreatorListSort>('name')
  const [minRatings, setMinRatings] = useState<number>(0)
  const [viewMode, setViewMode] = useState<CreatorsViewMode>('browse')
  const [showTeamChemistry, setShowTeamChemistry] = useState(false)
  const debouncedSearch = useDebounce(search, SEARCH_DEBOUNCE_MS)
  const activeSearch = debouncedSearch.trim()

  const {
    items,
    total,
    coverage,
    isPending,
    isFetchingMore,
    isError,
    hasMore,
    loadMore,
    refetch,
  } = useCreatorsList(
    { search: activeSearch || undefined, sort, minRatings: minRatings || undefined },
    undefined,
    // Browse and discovery are exclusive tabs. Keeping the browse read
    // mounted under the hidden tab issues a `/creators` request the reader
    // never asked for, so it runs only while the browse view is on screen
    // (#7620).
    viewMode === 'browse',
  )
  const {
    data: teamChemistry,
    isError: teamChemistryError,
    refetch: refetchTeamChemistry,
  } = useCreatorTeamChemistry(viewMode === 'browse' && showTeamChemistry)
  // Discovery is an optional exploration mode, so it only queries once visible.
  const {
    data: discoveries,
    isPending: discoveriesPending,
    isError: discoveriesError,
    refetch: refetchDiscoveries,
  } = useCreatorDiscoveries(viewMode === 'discover')

  const {
    selectedKeys,
    selectionParam,
    selectionCount,
    canCompare,
    toggle: toggleSelection,
    compare: handleCompare,
    clear: handleClearSelection,
  } = useCreatorSelection(items)

  const hasItems = items.length > 0
  const ratingsPartial = coverage != null && !coverage.ratings_complete
  const showFirstLoadError = isError && !hasItems
  const showMoreError = isError && hasItems

  return (
    <div className="mx-auto w-full max-w-5xl px-4 md:px-6">
      <h1 className="cover-wall-backing w-fit text-xl font-bold md:text-2xl" style={{ color: 'var(--theme-text-primary)' }}>
        Creators you rated
      </h1>
      <p className="cover-wall-backing mt-1 w-fit text-sm" style={{ color: 'var(--theme-text-muted)' }}>
        Explore the people behind your comics.
      </p>

      <ViewModeToggle mode={viewMode} onChange={setViewMode} />

      {viewMode === 'browse' && (
        <>
          <CreatorBrowseControls
            search={search}
            sort={sort}
            minRatings={minRatings}
            onSearch={setSearch}
            onSort={setSort}
            onMinRatings={setMinRatings}
          />

          {selectionCount > 0 && (
            <div
              className="sticky top-16 z-10 mt-4 rounded-xl border p-3 md:p-4"
              style={{
                borderColor: 'var(--theme-primary-action)',
                backgroundColor: 'color-mix(in srgb, var(--theme-primary-action) 6%, var(--theme-bg-page))',
              }}
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-3">
                  <span className="text-sm font-semibold" style={{ color: 'var(--theme-text-primary)' }}>
                    {selectionCount} of {MAX_COMPARISON_SELECTION} selected for comparison
                  </span>
                  {canCompare && (
                    <button
                      type="button"
                      onClick={handleCompare}
                      className="min-h-10 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                      style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
                    >
                      Compare
                    </button>
                  )}
                </div>
                <button
                  type="button"
                  onClick={handleClearSelection}
                  className="min-h-9 text-sm font-medium underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  style={{ color: 'var(--theme-text-muted)' }}
                >
                  Clear selection
                </button>
              </div>
            </div>
          )}

          {showFirstLoadError ? (
            <div role="alert" className="surface-panel mt-6 rounded-xl border p-4 md:p-6" style={{ borderColor: 'var(--theme-danger)' }}>
              <p className="text-sm font-bold" style={{ color: 'var(--theme-text-primary)' }}>
                Could not load your creators
              </p>
              <p className="mt-1 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
                Your data is unchanged. Please try again.
              </p>
              <button
                type="button"
                onClick={refetch}
                className="mt-4 min-h-11 rounded-lg px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                style={{ backgroundColor: 'var(--theme-primary-action)', color: 'var(--theme-primary-action-text)' }}
              >
                Try again
              </button>
            </div>
          ) : isPending ? (
            <div aria-label="Loading creators" className="mt-6 space-y-2">
              {[0, 1, 2, 3].map((row) => (
                <div key={row} className="h-14 animate-pulse rounded-xl" style={{ backgroundColor: 'var(--theme-bg-panel)' }} />
              ))}
            </div>
          ) : (
            <section aria-labelledby="creators-results-heading" className="mt-6">
              <h2 id="creators-results-heading" className="cover-wall-backing w-fit px-1 text-base font-bold md:text-lg" style={{ color: 'var(--theme-text-primary)' }}>
                Your rated creators
              </h2>

              {ratingsPartial && (
                <p className="mt-1 text-xs" style={{ color: 'var(--theme-text-muted)' }} role="note">
                  Partial list: some rated issues are still missing creator metadata. Counts shown are lower
                  bounds, not exhaustive totals.
                </p>
              )}

              {hasItems ? (
                <>
                  <p className="mt-1 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
                    Showing {items.length} of {total} creators
                  </p>
                  <ul className="mt-3 grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
                    {items.map((item) => (
                      <CreatorDirectoryCard
                        key={item.canonical_creator_key}
                        item={item}
                        isSelected={selectedKeys.has(item.canonical_creator_key)}
                        onToggle={() => toggleSelection(item.canonical_creator_key)}
                        selectionCount={selectionCount}
                        maxSelection={MAX_COMPARISON_SELECTION}
                        detailReturnKeys={selectionParam || undefined}
                      />
                    ))}
                  </ul>
                </>
              ) : activeSearch ? (
                <p className="mt-2 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
                  No creators match “{activeSearch}”.
                </p>
              ) : (
                <p className="cover-wall-backing mt-2 w-fit px-1 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
                  No rated creators yet. Rating an issue adds its creators here.
                </p>
              )}

              {showMoreError && (
                <p role="alert" className="mt-4 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
                  Could not load more creators. Creators already listed are still shown.
                </p>
              )}

              {hasMore && (
                <button
                  type="button"
                  onClick={() => {
                    void loadMore()
                  }}
                  disabled={isFetchingMore}
                  className="mt-4 min-h-11 w-full rounded-xl border px-4 py-2 text-sm font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-60 sm:w-auto"
                  style={{ borderColor: 'var(--theme-border)', color: 'var(--theme-text-primary)' }}
                >
                  {isFetchingMore ? 'Loading more…' : 'Load more'}
                </button>
              )}
            </section>
          )}

          <button
            type="button"
            onClick={() => setShowTeamChemistry((visible) => !visible)}
            aria-expanded={showTeamChemistry}
            className="cover-wall-backing mt-6 min-h-10 rounded-lg border px-4 py-2 text-sm font-semibold"
            style={{ borderColor: 'var(--theme-border)', color: 'var(--theme-text-primary)' }}
          >
            {showTeamChemistry ? 'Hide team chemistry' : 'Show team chemistry'}
          </button>
          {showTeamChemistry && teamChemistry && <CreatorTeamChemistrySection data={teamChemistry} />}
          {showTeamChemistry && teamChemistryError && (
            <p role="alert" className="mt-6 text-sm" style={{ color: 'var(--theme-text-muted)' }}>
              Could not load team chemistry. Your creators and ratings are unchanged.
              <button
                type="button"
                onClick={() => {
                  void refetchTeamChemistry()
                }}
                className="ml-2 underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                style={{ color: 'var(--theme-text-primary)' }}
              >
                Try again
              </button>
            </p>
          )}
        </>
      )}

      {viewMode === 'discover' && (
        <section aria-labelledby="creator-discovery-mode-heading" className="mt-6">
          <h2 id="creator-discovery-mode-heading" className="sr-only">
            Taste discovery
          </h2>
          {discoveriesError ? (
            <p role="alert" className="text-sm" style={{ color: 'var(--theme-text-muted)' }}>
              Could not load taste discoveries. Your creators and ratings are unchanged.
              <button
                type="button"
                onClick={() => {
                  void refetchDiscoveries()
                }}
                className="ml-2 underline focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                style={{ color: 'var(--theme-text-primary)' }}
              >
                Try again
              </button>
            </p>
          ) : discoveriesPending ? (
            <div aria-label="Loading discoveries" className="space-y-2">
              {[0, 1, 2].map((row) => (
                <div
                  key={row}
                  className="h-14 animate-pulse rounded-xl"
                  style={{ backgroundColor: 'var(--theme-bg-panel)' }}
                />
              ))}
            </div>
          ) : discoveries ? (
            <CreatorDiscoverySection data={discoveries} />
          ) : null}
        </section>
      )}
    </div>
  )
}
