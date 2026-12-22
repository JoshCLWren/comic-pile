import { useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { creatorsApi } from '../services/api-creators'
import { customCBLApi } from '../services/api-custom-cbl'
import { threadsApi } from '../services/api-threads'
import { useDebounce } from '../hooks/useDebounce'
import { queryKeys } from '../query/queryKeys'
import { creatorRoutePath, parseCreatorKey } from '../utils/creatorKey'

const SEARCH_DEBOUNCE_MS = 300
const RESULT_LIMIT = 12
/**
 * Bounded creator directory page read once per Search visit. The list endpoint
 * serves at most 50 rows, so one page is the largest allowed read; matches are
 * then hit-tested in memory against the debounced term (#7620).
 */
const CREATOR_SEARCH_PAGE_SIZE = 50

function SectionHeader({ id, title, count }: { id: string; title: string; count?: number }) {
  return (
    <div className="mb-3 flex items-baseline justify-between gap-3">
      <h2 id={id} className="text-base font-bold text-[var(--theme-text-primary)]">{title}</h2>
      {count !== undefined ? (
        <span className="text-xs text-[var(--theme-text-dim)]">{count} result{count === 1 ? '' : 's'}</span>
      ) : null}
    </div>
  )
}

function ResultState({
  isPending,
  isError,
  onRetry,
  empty,
  emptyMessage,
}: {
  isPending: boolean
  isError: boolean
  onRetry: () => void
  empty: boolean
  emptyMessage: string
}) {
  if (isPending) return <p className="text-sm text-[var(--theme-text-muted)]">Searching…</p>
  if (isError) {
    return (
      <div className="surface-panel p-3 text-sm">
        <p className="text-[var(--theme-text-muted)]">Could not load this category.</p>
        <button
          type="button"
          onClick={onRetry}
          className="mt-2 min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-medium text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Retry
        </button>
      </div>
    )
  }
  if (empty) return <p className="text-sm text-[var(--theme-text-muted)]">{emptyMessage}</p>
  return null
}

export default function SearchPage() {
  const [query, setQuery] = useState('')
  const debouncedQuery = useDebounce(query, SEARCH_DEBOUNCE_MS)
  const searchTerm = debouncedQuery.trim()
  const enabled = searchTerm.length > 0

  const activeThreads = useQuery({
    queryKey: queryKeys.search.threads('active', searchTerm),
    queryFn: ({ signal }) =>
      threadsApi.list({ search: searchTerm, page_size: RESULT_LIMIT }, null, { signal }),
    enabled,
    staleTime: 30_000,
  })

  const completedThreads = useQuery({
    queryKey: queryKeys.search.threads('completed', searchTerm),
    queryFn: ({ signal }) =>
      threadsApi.listCompleted(searchTerm, 'title', null, RESULT_LIMIT, { signal }),
    enabled,
    staleTime: 30_000,
  })

  // The list reads are term-independent for Reading Lists (matches are filtered
  // in memory below) and the empty state is a local hit-test on the term, so
  // both keep one canonical key across debounced terms. Re-keying them per term
  // re-issued the identical request for every keystroke round (#7620).
  const readingLists = useQuery({
    queryKey: queryKeys.search.readingListsAll(),
    queryFn: () => customCBLApi.list(),
    enabled: true,
    staleTime: 30_000,
  })

  const creators = useQuery({
    queryKey: queryKeys.search.creatorsAll(),
    queryFn: ({ signal }) => creatorsApi.getList({ limit: CREATOR_SEARCH_PAGE_SIZE }, { signal }),
    enabled: true,
    staleTime: 30_000,
  })

  const filteredLists = useMemo(() => {
    const items = readingLists.data ?? []
    const needle = searchTerm.toLowerCase()
    if (!needle) return []
    return items.filter((item) => item.name.toLowerCase().includes(needle)).slice(0, RESULT_LIMIT)
  }, [readingLists.data, searchTerm])

  const creatorMatches = useMemo(() => {
    const items = creators.data?.items ?? []
    const needle = searchTerm.toLowerCase()
    if (!needle) return { items: [], total: 0 }
    return {
      items: items
        .filter((creator) => creator.display_name.toLowerCase().includes(needle))
        .slice(0, RESULT_LIMIT),
      total: items.length,
    }
  }, [creators.data, searchTerm])

  const activeItems = activeThreads.data?.threads ?? []
  const completedItems = completedThreads.data?.threads ?? []
  const creatorItems = creatorMatches.items

  // Both term-independent reads load with the first debounced term and stay
  // cached, so a later term never refetches them. A cached read that is still
  // fetching for a new term means "searching", never "no match" (#7620).
  const readingListsSearching = readingLists.isPending || readingLists.isFetching
  const creatorsSearching = creators.isPending || creators.isFetching

  return (
    <div className="space-y-6">
      <header className="space-y-1">
        <h1 className="text-2xl font-black text-[var(--theme-text-primary)]">Search</h1>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Find owned comics and series, Reading Lists, and creators.
        </p>
      </header>

      <div>
        <label htmlFor="collection-search" className="sr-only">Search your collection</label>
        <input
          id="collection-search"
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search comics, series, lists, creators…"
          autoComplete="off"
          className="w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 py-3 text-sm text-[var(--theme-text-primary)] placeholder:text-[var(--theme-text-dim)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        />
      </div>

      {!enabled ? (
        <p className="text-sm text-[var(--theme-text-muted)]">
          Enter a search term to find results across your collection.
        </p>
      ) : (
        <div className="space-y-8">
          <section aria-labelledby="search-series">
            <SectionHeader id="search-series" title="Comics & series" count={activeItems.length + completedItems.length} />
            <ResultState
              isPending={activeThreads.isPending || completedThreads.isPending}
              isError={activeThreads.isError && completedThreads.isError}
              onRetry={() => { void activeThreads.refetch(); void completedThreads.refetch() }}
              empty={!activeThreads.isPending && !completedThreads.isPending && activeItems.length === 0 && completedItems.length === 0}
              emptyMessage="No matching comics or series found."
            />
            {activeThreads.isError && !completedThreads.isError ? (
              <div className="mb-3 text-xs text-[var(--theme-text-muted)]">Active series could not be loaded. <button type="button" className="underline" onClick={() => void activeThreads.refetch()}>Retry</button></div>
            ) : null}
            {completedThreads.isError && !activeThreads.isError ? (
              <div className="mb-3 text-xs text-[var(--theme-text-muted)]">Completed series could not be loaded. <button type="button" className="underline" onClick={() => void completedThreads.refetch()}>Retry</button></div>
            ) : null}
            {(activeItems.length > 0 || completedItems.length > 0) ? (
              <div className="space-y-4">
                {activeItems.length > 0 ? (
                  <div>
                    <p className="mb-2 text-xs font-medium text-[var(--theme-text-dim)]">Active</p>
                    <ul className="space-y-2">
                      {activeItems.map((thread) => (
                        <li key={`a-${thread.id}`}>
                          <Link to={`/thread/${thread.id}`} className="surface-panel block p-3 hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
                            <span className="block text-sm font-semibold text-[var(--theme-text-primary)]">{thread.title}</span>
                            <span className="block text-xs text-[var(--theme-text-muted)]">Series</span>
                          </Link>
                        </li>
                      ))}
                    </ul>
                  </div>
                ) : null}
                {completedItems.length > 0 ? (
                  <div>
                    <p className="mb-2 text-xs font-medium text-[var(--theme-text-dim)]">Completed</p>
                    <ul className="space-y-2">
                      {completedItems.map((thread) => (
                        <li key={`c-${thread.id}`}>
                          <Link to={`/thread/${thread.id}`} className="surface-panel block p-3 hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
                            <span className="block text-sm font-semibold text-[var(--theme-text-primary)]">{thread.title}</span>
                            <span className="block text-xs text-[var(--theme-text-muted)]">Completed series</span>
                          </Link>
                        </li>
                      ))}
                    </ul>
                  </div>
                ) : null}
              </div>
            ) : null}
          </section>

          <section aria-labelledby="search-lists">
            <SectionHeader id="search-lists" title="Reading Lists" count={filteredLists.length} />
            <ResultState
              isPending={readingListsSearching}
              isError={readingLists.isError}
              onRetry={() => void readingLists.refetch()}
              empty={!readingLists.isPending && !readingLists.isError && filteredLists.length === 0}
              emptyMessage="No matching Reading Lists found."
            />
            {filteredLists.length > 0 ? (
              <ul className="space-y-2">
                {filteredLists.map((list) => (
                  <li key={list.id}>
                    <Link to={`/reading-lists/${list.id}`} className="surface-panel block p-3 hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
                      <span className="block text-sm font-semibold text-[var(--theme-text-primary)]">{list.name}</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">
                        {list.issue_count} {list.issue_count === 1 ? 'issue' : 'issues'}
                      </span>
                    </Link>
                  </li>
                ))}
              </ul>
            ) : null}
          </section>

          <section aria-labelledby="search-creators">
            <SectionHeader id="search-creators" title="Creators" count={creatorItems.length} />
            <ResultState
              isPending={creatorsSearching}
              isError={creators.isError}
              onRetry={() => void creators.refetch()}
              empty={!creators.isPending && !creators.isError && creatorItems.length === 0}
              emptyMessage="No matching creators found."
            />
            {creatorItems.length > 0 ? (
              <ul className="space-y-2">
                {creatorItems.map((creator) => {
                  const key = creator.canonical_creator_key
                  const path = parseCreatorKey(key) != null ? creatorRoutePath(key) : null
                  const content = (
                    <>
                      <span className="block text-sm font-semibold text-[var(--theme-text-primary)]">{creator.display_name}</span>
                      <span className="block text-xs text-[var(--theme-text-muted)]">
                        {creator.normalized_roles.join(', ') || 'Creator'}
                      </span>
                    </>
                  )
                  return (
                    <li key={key}>
                      {path ? (
                        <Link to={path} className="surface-panel block p-3 hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">
                          {content}
                        </Link>
                      ) : (
                        <div className="surface-panel p-3">{content}</div>
                      )}
                    </li>
                  )
                })}
              </ul>
            ) : null}
          </section>
        </div>
      )}
    </div>
  )
}
