import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link, useSearchParams } from 'react-router-dom'
import { customCBLApi } from '../../services/api-custom-cbl'
import { areaStaleTime } from '../../query/libraryVersionFreshness'
import { queryKeys } from '../../query/queryKeys'
import { useIssueCards, indexIssueCards } from '../../hooks/useIssueCards'
import { ownedListTitle, readerDescription } from '../../utils/cblSourceDisplay'
import { ReadingListCoverStrip } from './ReadingListCoverStrip'
import DataSourceCredit, { comicVineSource } from '../DataSourceCredit'

/**
 * Cover/progress hydration budget per page. The saved-list collection itself
 * is always fully available for search and paging; only the visible page's
 * bounded preview ids pay for cover cards (#6198, #6721).
 */
const INDEX_PAGE_SIZE = 6

/** Five covers per tile; six visible tiles cap the shared card batch at 30. */
const COVERS_PER_LIST = 5

/**
 * Night Shift Reading Lists index: real owned lists with real cover art and
 * progress.
 *
 * The collection read is the only per-list request: the server returns exact
 * progress counts and the first five authored issue ids in one owner-scoped,
 * set-based projection. The gallery never opens full readers, never loads a
 * list's eligibility graph, and never hydrates entries it will not display.
 * One bounded issue-card batch covers at most 30 preview ids across the visible
 * page. Search and pagination always operate on the whole owned collection.
 */
export function ReadingListIndexGallery() {
  const [searchParams, setSearchParams] = useSearchParams()
  const search = searchParams.get('q') ?? ''
  const requestedPage = Number.parseInt(searchParams.get('page') ?? '', 10)
  const page = Number.isInteger(requestedPage) && requestedPage > 1 ? requestedPage - 1 : 0
  const listsQuery = useQuery({
    queryKey: queryKeys.customCBLs.list(),
    queryFn: () => customCBLApi.list(),
    staleTime: areaStaleTime(30_000),
  })
  const allLists = useMemo(() => listsQuery.data ?? [], [listsQuery.data])
  const normalizedSearch = search.trim().toLowerCase()
  const filteredLists = useMemo(() => {
    if (!normalizedSearch) return allLists
    return allLists.filter((list) =>
      [list.name, ownedListTitle(list).title].some((name) => name.toLowerCase().includes(normalizedSearch)),
    )
  }, [allLists, normalizedSearch])
  const pageCount = Math.max(1, Math.ceil(filteredLists.length / INDEX_PAGE_SIZE))
  const currentPage = Math.min(page, pageCount - 1)
  const pageStart = currentPage * INDEX_PAGE_SIZE
  const visibleLists = useMemo(
    () => filteredLists.slice(pageStart, pageStart + INDEX_PAGE_SIZE),
    [filteredLists, pageStart],
  )
  const previewIssueIds = useMemo(
    () =>
      [...new Set(
        visibleLists.flatMap((list) =>
          (list.preview_issue_ids ?? []).slice(0, COVERS_PER_LIST),
        ),
      )]
        .filter((id) => Number.isInteger(id) && id > 0)
        .sort((a, b) => a - b),
    [visibleLists],
  )
  const cardsQuery = useIssueCards(previewIssueIds)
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
        No saved Reading Lists yet. Add a catalog list or create a custom list.
      </p>
    )
  }

  const resultStart = filteredLists.length === 0 ? 0 : pageStart + 1
  const resultEnd = Math.min(pageStart + INDEX_PAGE_SIZE, filteredLists.length)
  const resultCountLabel = normalizedSearch
    ? `${filteredLists.length} of ${allLists.length} ${allLists.length === 1 ? 'list' : 'lists'} match “${search.trim()}”`
    : `${allLists.length} saved ${allLists.length === 1 ? 'list' : 'lists'}`
  const setFollowingQuery = (nextSearch: string, nextPage: number) => {
    setSearchParams((current) => {
      const next = new URLSearchParams(current)
      if (nextSearch) next.set('q', nextSearch)
      else next.delete('q')
      if (nextPage > 0) next.set('page', String(nextPage + 1))
      else next.delete('page')
      return next
    }, { replace: true })
  }
  const changeSearch = (next: string) => {
    setFollowingQuery(next, 0)
  }
  const changePage = (next: number) => {
    setFollowingQuery(search, Math.max(0, Math.min(pageCount - 1, next)))
  }
  const discoverParams = new URLSearchParams({ view: 'discover', q: search.trim() })

  return (
    <section aria-label="Lists you follow" data-testid="reading-list-index-gallery">
      <p role="status" aria-live="polite" className="text-xs font-bold text-[var(--theme-text-muted)]">
        {resultCountLabel}
      </p>

      <div className="mt-3 flex flex-wrap items-center gap-2">
        <label htmlFor="reading-list-search" className="sr-only">Search lists I follow</label>
        <input
          id="reading-list-search"
          type="search"
          value={search}
          onChange={(event) => changeSearch(event.target.value)}
          placeholder="Search lists I follow"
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
        <div className="surface-panel mt-3 rounded-xl p-4">
          <p className="text-sm text-[var(--theme-text-muted)]">
            No saved Reading Lists match “{search.trim()}”. Clear the search to browse every saved list.
          </p>
          <Link
            to={`/reading-lists?${discoverParams.toString()}`}
            className="action-quiet mt-3 inline-flex min-h-11 items-center rounded-lg px-3 text-sm font-bold"
          >
            Search Discover for ‘{search.trim()}’
          </Link>
        </div>
      ) : (
        <>
          <ul id="reading-list-results" className="mt-3 grid gap-3 md:grid-cols-2 xl:grid-cols-3">
            {visibleLists.map((list) => {
              const { title, context } = ownedListTitle(list)
              const description = readerDescription(list.description)
              const activeCount = list.active_count
              const storedReadCount = list.read_count
              const summaryReady = activeCount != null && storedReadCount != null
              // Same rules the full reader applies: skipped entries leave the
              // denominator, and an all-skipped list reports no active issues.
              const total = summaryReady && list.issue_count > 0 ? activeCount : 0
              const readCount = summaryReady ? storedReadCount : 0
              const percent = total > 0 ? Math.round((readCount / total) * 100) : 0
              const progressLabel = !summaryReady
                ? 'Progress unavailable'
                : total > 0
                  ? `${readCount} / ${total} read`
                  : list.issue_count > 0
                    ? 'No active issues'
                    : 'No issues yet'
              return (
                <li key={list.id}>
                  <Link
                    to={`/reading-lists/${list.id}`}
                    className="surface-panel block h-full rounded-xl p-3 hover:bg-[var(--theme-bg-hover)] md:p-4"
                  >
                    <ReadingListCoverStrip
                      issueIds={(list.preview_issue_ids ?? []).slice(0, COVERS_PER_LIST)}
                      cardsByIssue={cardsByIssue}
                      label={`Covers in ${title}`}
                    />
                    <div className="mt-3 flex flex-wrap items-start justify-between gap-2">
                      <h3 className="min-w-0 max-w-full break-words text-base font-black text-[var(--theme-text-primary)]">{title}</h3>
                      <span className="rounded-full border border-[var(--theme-continuity-accent)] px-2 py-0.5 text-[11px] font-bold text-[var(--theme-continuity-accent)]">
                        {list.mode === 'strict' ? 'Strict order' : list.mode === 'unordered' ? 'Any order' : 'Loose order'}
                      </span>
                    </div>
                    {context && <p className="mt-1 text-xs text-[var(--theme-text-muted)]">{context}</p>}
                    {description && <p className="mt-1 line-clamp-2 text-xs text-[var(--theme-text-muted)]">{description}</p>}
                    {summaryReady && total > 0 ? (
                      <div
                        role="progressbar"
                        aria-label={`${title} progress`}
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
              onClick={() => changePage(currentPage - 1)}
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
              onClick={() => changePage(currentPage + 1)}
              disabled={currentPage >= pageCount - 1}
              className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-40"
            >
              Next
            </button>
          </nav>
          <DataSourceCredit className="mt-4" sources={[comicVineSource()]} />
        </>
      )}
    </section>
  )
}
