import { useMemo, useState } from 'react'
import { useQueries, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router-dom'
import { customCBLApi, type ReadingListReader as ReadingListView } from '../../services/api-custom-cbl'
import { queryKeys } from '../../query/queryKeys'
import { useIssueCards, indexIssueCards } from '../../hooks/useIssueCards'
import { ReadingListCoverStrip } from './ReadingListCoverStrip'

/**
 * Reader/cover hydration budget per page. The saved-list collection itself is
 * always fully available for search and paging; only the currently visible
 * page pays for reader projections and cover cards (#6198).
 */
const INDEX_PAGE_SIZE = 6

/**
 * Night Shift Reading Lists index: real owned lists with real cover art and
 * progress. One summary request, at most six bounded reader requests per page,
 * and one shared issue-card batch cover the visible gallery. Search and
 * pagination always operate on the whole owned collection.
 */
export function ReadingListIndexGallery() {
  const [search, setSearch] = useState('')
  const [page, setPage] = useState(0)
  const listsQuery = useQuery({
    queryKey: queryKeys.customCBLs.list(),
    queryFn: () => customCBLApi.list(),
    staleTime: 30_000,
  })
  const allLists = useMemo(() => listsQuery.data ?? [], [listsQuery.data])
  const normalizedSearch = search.trim().toLowerCase()
  const filteredLists = useMemo(() => {
    if (!normalizedSearch) return allLists
    return allLists.filter((list) => list.name.toLowerCase().includes(normalizedSearch))
  }, [allLists, normalizedSearch])
  const pageCount = Math.max(1, Math.ceil(filteredLists.length / INDEX_PAGE_SIZE))
  const currentPage = Math.min(page, pageCount - 1)
  const pageStart = currentPage * INDEX_PAGE_SIZE
  const visibleLists = useMemo(
    () => filteredLists.slice(pageStart, pageStart + INDEX_PAGE_SIZE),
    [filteredLists, pageStart],
  )
  const readerQueries = useQueries({
    queries: visibleLists.map((list) => ({
      queryKey: queryKeys.customCBLs.reader(list.id),
      queryFn: () => customCBLApi.getReader(list.id),
      enabled: listsQuery.isSuccess,
      staleTime: 30_000,
    })),
  })
  const readersById = useMemo(() => {
    const byId = new Map<number, ReadingListView>()
    readerQueries.forEach((query, index) => {
      const list = visibleLists[index]
      if (query.data && list) byId.set(list.id, query.data)
    })
    return byId
  }, [readerQueries, visibleLists])
  const issueIds = useMemo(
    () =>
      [...new Set(
        [...readersById.values()].flatMap((reader) =>
          (reader.entries ?? []).map((entry) => entry.issue_id),
        ),
      )]
        .filter((id) => Number.isInteger(id) && id > 0)
        .sort((a, b) => a - b),
    [readersById],
  )
  const cardsQuery = useIssueCards(issueIds)
  const cardsByIssue = useMemo(() => indexIssueCards(cardsQuery.data), [cardsQuery.data])

  if (listsQuery.isPending) {
    return <p role="status" className="text-sm text-[var(--theme-text-muted)]">Loading saved Reading Lists…</p>
  }
  if (listsQuery.isError) {
    return (
      <div role="alert" className="surface-panel rounded-xl p-4">
        <p className="text-sm text-[var(--theme-danger)]">Unable to load saved Reading Lists.</p>
        <button
          type="button"
          onClick={() => void listsQuery.refetch()}
          className="mt-2 min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
        >
          Retry lists
        </button>
      </div>
    )
  }
  if (allLists.length === 0) {
    return (
      <p className="surface-panel rounded-xl p-4 text-sm text-[var(--theme-text-muted)]">
        No saved Reading Lists yet. Create one with the builder below; lists do not need a Reading Plan.
      </p>
    )
  }

  const resultStart = filteredLists.length === 0 ? 0 : pageStart + 1
  const resultEnd = Math.min(pageStart + INDEX_PAGE_SIZE, filteredLists.length)
  const resultCountLabel = normalizedSearch
    ? `${filteredLists.length} of ${allLists.length} ${allLists.length === 1 ? 'list' : 'lists'} match “${search.trim()}”`
    : `${allLists.length} saved ${allLists.length === 1 ? 'list' : 'lists'}`
  const changeSearch = (next: string) => {
    setSearch(next)
    setPage(0)
  }

  return (
    <section aria-labelledby="reading-list-gallery-heading" data-testid="reading-list-index-gallery">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 id="reading-list-gallery-heading" className="text-lg font-black text-[var(--theme-text-primary)]">
            Saved Reading Lists
          </h2>
          <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
            Saved Reading Lists, including lists not attached to a plan.
          </p>
        </div>
        <p role="status" aria-live="polite" className="text-xs font-bold text-[var(--theme-text-muted)]">
          {resultCountLabel}
        </p>
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-2">
        <label htmlFor="reading-list-search" className="sr-only">Search saved Reading Lists by name</label>
        <input
          id="reading-list-search"
          type="search"
          value={search}
          onChange={(event) => changeSearch(event.target.value)}
          placeholder="Search saved Reading Lists by name"
          autoComplete="off"
          className="min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 text-sm text-[var(--theme-text-primary)] placeholder:text-[var(--theme-text-muted)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] md:w-auto md:min-w-72 md:flex-1"
        />
        {search.trim() ? (
          <button
            type="button"
            onClick={() => changeSearch('')}
            className="action-quiet min-h-11 rounded-lg px-3 text-sm font-bold"
          >
            Clear search
          </button>
        ) : null}
      </div>

      {filteredLists.length === 0 ? (
        <p className="surface-panel mt-3 rounded-xl p-4 text-sm text-[var(--theme-text-muted)]">
          No saved Reading Lists match “{search.trim()}”. Clear the search to browse every saved list.
        </p>
      ) : (
        <>
          <ul id="reading-list-results" className="mt-3 grid gap-3 md:grid-cols-2 xl:grid-cols-3">
            {visibleLists.map((list, index) => {
              const readerQuery = readerQueries[index]
              const reader = readersById.get(list.id)
              const entries = reader?.entries ?? []
              const active = entries.filter((entry) => !entry.skipped)
              const readCount = active.filter((entry) => entry.status === 'read').length
              const total = entries.length > 0 ? active.length : list.issue_count
              const percent = total > 0 ? Math.round((readCount / total) * 100) : 0
              const progressLabel = readerQuery?.isPending
                ? 'Loading progress…'
                : readerQuery?.isError
                  ? 'Progress unavailable'
                  : total > 0
                    ? `${readCount} / ${total} read`
                    : entries.length > 0
                      ? 'No active issues'
                      : 'No issues yet'
              return (
                <li key={list.id}>
                  <Link
                    to={`/reading-lists/${list.id}`}
                    className="surface-panel block h-full rounded-xl p-3 hover:bg-[var(--theme-bg-hover)] md:p-4"
                  >
                    <ReadingListCoverStrip
                      issueIds={entries.map((entry) => entry.issue_id)}
                      cardsByIssue={cardsByIssue}
                      label={`Covers in ${list.name}`}
                    />
                    <div className="mt-3 flex flex-wrap items-start justify-between gap-2">
                      <h3 className="min-w-0 text-base font-black text-[var(--theme-text-primary)]">{list.name}</h3>
                      <span className="rounded-full border border-[var(--theme-continuity-accent)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-continuity-accent)]">
                        {list.mode === 'strict' ? 'Strict order' : 'Loose order'}
                      </span>
                    </div>
                    <p className="mt-1 line-clamp-2 text-xs text-[var(--theme-text-muted)]">
                      {list.description ?? 'Saved Reading List'}
                    </p>
                    {reader && total > 0 ? (
                      <div
                        role="progressbar"
                        aria-label={`${list.name} progress`}
                        aria-valuemin={0}
                        aria-valuemax={total}
                        aria-valuenow={readCount}
                        className="mt-3 h-2 overflow-hidden rounded-full bg-[var(--theme-bg-hover)]"
                      >
                        <div
                          className="h-full rounded-full bg-[var(--theme-continuity-accent)]"
                          style={{ width: `${percent}%` }}
                        />
                      </div>
                    ) : null}
                    <p className="mt-2 text-xs font-bold text-[var(--theme-text-primary)]">{progressLabel}</p>
                  </Link>
                </li>
              )
            })}
          </ul>

          <nav
            aria-label="Saved Reading Lists pages"
            className="mt-3 flex flex-wrap items-center justify-between gap-2"
          >
            <button
              type="button"
              onClick={() => setPage((value) => Math.max(0, value - 1))}
              disabled={currentPage === 0}
              className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-40"
            >
              Previous
            </button>
            <p role="status" aria-live="polite" className="text-xs font-bold text-[var(--theme-text-muted)]">
              Showing {resultStart}–{resultEnd} of {filteredLists.length}
            </p>
            <button
              type="button"
              onClick={() => setPage((value) => Math.min(pageCount - 1, value + 1))}
              disabled={currentPage >= pageCount - 1}
              className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-40"
            >
              Next
            </button>
          </nav>
        </>
      )}
    </section>
  )
}
