import { useMemo } from 'react'
import { useQueries, useQuery } from '@tanstack/react-query'
import { Link } from 'react-router-dom'
import { customCBLApi, type ReadingListReader as ReadingListView } from '../../services/api-custom-cbl'
import { queryKeys } from '../../query/queryKeys'
import { useIssueCards, indexIssueCards } from '../../hooks/useIssueCards'
import { ReadingListCoverStrip } from './ReadingListCoverStrip'

/** Only the first screen of saved lists reads a reader projection on the index. */
const INDEX_PAGE_SIZE = 6

/**
 * Night Shift Reading Lists index: real owned lists with real cover art and
 * progress. One summary request, at most six bounded reader requests, and one
 * shared issue-card batch cover the whole visible gallery.
 */
export function ReadingListIndexGallery() {
  const listsQuery = useQuery({
    queryKey: queryKeys.customCBLs.list(),
    queryFn: () => customCBLApi.list(),
    staleTime: 30_000,
  })
  const visibleLists = useMemo(() => (listsQuery.data ?? []).slice(0, INDEX_PAGE_SIZE), [listsQuery.data])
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
  if (visibleLists.length === 0) {
    return (
      <p className="surface-panel rounded-xl p-4 text-sm text-[var(--theme-text-muted)]">
        No saved Reading Lists yet. Create one with the builder below; lists do not need a Reading Plan.
      </p>
    )
  }

  return (
    <section aria-labelledby="reading-list-gallery-heading" data-testid="reading-list-index-gallery">
      <h2 id="reading-list-gallery-heading" className="text-lg font-black text-[var(--theme-text-primary)]">
        Saved Reading Lists
      </h2>
      <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
        Saved Reading Lists, including lists not attached to a plan.
      </p>
      <ul className="mt-3 grid gap-3 md:grid-cols-2 xl:grid-cols-3">
        {visibleLists.map((list) => {
          const reader = readersById.get(list.id)
          const entries = reader?.entries ?? []
          const active = entries.filter((entry) => !entry.skipped)
          const readCount = active.filter((entry) => entry.status === 'read').length
          const total = entries.length > 0 ? active.length : list.issue_count
          const percent = total > 0 ? Math.round((readCount / total) * 100) : 0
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
                <p className="mt-2 text-xs font-bold text-[var(--theme-text-primary)]">
                  {reader
                    ? `${readCount} / ${total} read`
                    : `${total} ${total === 1 ? 'issue' : 'issues'}`}
                </p>
              </Link>
            </li>
          )
        })}
      </ul>
    </section>
  )
}
