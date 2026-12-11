import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { ComicIssueCover } from './ComicIssueCard'
import { hasLibraryFilters, useLibraryFacets, useLibrarySearch } from '../hooks/useLibrarySearch'
import type { LibrarySearchKeyOptions } from '../query/librarySearchKeys'
import type {
  LibraryFacetsResponse,
  LibrarySearchResponse,
} from '../services/api-library-search'
import {
  isBoolean,
  isNumber,
  isObject,
  isString,
} from '../utils/runtimeChecks'

type Selection = Pick<
  LibrarySearchKeyOptions,
  'tag' | 'character' | 'team' | 'creator' | 'story_arc'
>

type SearchItem = LibrarySearchResponse['items'][number]

const SELECTION_KEYS = ['character', 'team', 'creator', 'story_arc', 'tag'] as const
/** Panel browse state survives a details round trip within the browser tab. */
const STORAGE_KEY = 'comic-pile:library-search:v1'
/** Bound how many cached pages a restored row may walk; the server is bounded too. */
const MAX_RESTORED_PAGES = 50

interface StoredPanelState {
  open: boolean
  draft: string
  scope: 'library' | 'queue'
  selection: Selection
  selectedIssueId: number | null
  pagesLoaded: number
  returnFocus: boolean
}

/** Map a wire facet kind to the matching key option; unknown kinds are ignored. */
function facetParam(kind: string): keyof Selection | undefined {
  switch (kind) {
    case 'character':
    case 'team':
    case 'creator':
    case 'story_arc':
    case 'tag':
      return kind
    default:
      return undefined
  }
}

/** Human label for a wire facet kind, falling back to the kind itself. */
function groupLabel(kind: string): string {
  switch (kind) {
    case 'character':
      return 'Characters'
    case 'team':
      return 'Teams'
    case 'creator':
      return 'Creators'
    case 'story_arc':
      return 'Story arcs'
    case 'tag':
      return 'Your tags'
    default:
      return kind
  }
}

const GROUP_ORDER = ['character', 'team', 'creator', 'story_arc', 'tag']

function toggleValue(current: string | undefined, value: string): string | undefined {
  const selected = current ? current.split(',').filter(Boolean) : []
  const index = selected.indexOf(value)
  if (index >= 0) selected.splice(index, 1)
  else selected.push(value)
  return selected.length ? selected.join(',') : undefined
}

function isSelected(current: string | undefined, value: string): boolean {
  return current ? current.split(',').includes(value) : false
}

/** Every selected facet value plus the title search counts as one active filter. */
function countActiveFilters(selection: Selection, query: string): number {
  let count = query.trim() ? 1 : 0
  for (const key of SELECTION_KEYS) {
    const value = selection[key]
    if (value) count += value.split(',').filter(Boolean).length
  }
  return count
}

function readStoredState(): StoredPanelState | null {
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    // SAFETY: JSON.parse returns the shape this module wrote; every field is
    // validated with the shared runtime guards below before it is used.
    const parsed = JSON.parse(raw) as unknown
    if (!isObject(parsed)) return null

    const selection: Selection = {}
    if (isObject(parsed.selection)) {
      for (const key of SELECTION_KEYS) {
        const value = parsed.selection[key]
        if (isString(value)) selection[key] = value
      }
    }
    const pages = isNumber(parsed.pagesLoaded) ? Math.trunc(parsed.pagesLoaded) : 1
    return {
      open: isBoolean(parsed.open) ? parsed.open : false,
      draft: isString(parsed.draft) ? parsed.draft : '',
      scope: parsed.scope === 'queue' ? 'queue' : 'library',
      selection,
      selectedIssueId: isNumber(parsed.selectedIssueId) ? parsed.selectedIssueId : null,
      pagesLoaded: Math.min(Math.max(pages, 1), MAX_RESTORED_PAGES),
      returnFocus: isBoolean(parsed.returnFocus) ? parsed.returnFocus : false,
    }
  } catch {
    return null
  }
}

function writeStoredState(state: StoredPanelState): void {
  try {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(state))
  } catch {
    // Storage may be unavailable (private mode); restoration is best-effort.
  }
}

interface LibrarySearchPanelProps {
  /** Initial scope; the Queue page starts focused on queued series. */
  initialScope?: 'library' | 'queue'
}

/**
 * Read-only library/Queue discovery panel (#5959, refined by #6645).
 *
 * Provider metadata facets and the reader's editable tags are shown in
 * separate groups. Every filter is resolved on the server with one bounded
 * statement per request and a keyset cursor; this panel never calls a provider
 * from a card and never writes Roll eligibility. Values are never rewritten:
 * the cover URL rendered here is the provider CDN URL copied by the server.
 *
 * The browse state (query, filters, selected row) is retained per tab so a
 * details round trip returns to the exact row and restores its keyboard focus.
 * Results use shared cover presentation, keep server order while de-duplicating
 * pages, and distinguish an empty collection from a filtered no-match or a
 * failed request with a scoped Retry.
 */
export default function LibrarySearchPanel({
  initialScope = 'library',
}: LibrarySearchPanelProps) {
  const restored = useMemo(readStoredState, [])
  const [open, setOpen] = useState(restored?.open ?? false)
  const [draft, setDraft] = useState(restored?.draft ?? '')
  const [q, setQ] = useState(restored?.draft.trim() ?? '')
  const [scope, setScope] = useState<'library' | 'queue'>(restored?.scope ?? initialScope)
  const [selection, setSelection] = useState<Selection>(restored?.selection ?? {})
  const [selectedIssueId, setSelectedIssueId] = useState<number | null>(
    restored?.selectedIssueId ?? null,
  )
  // A restored row waits for its page to render before taking focus back.
  const [focusTarget, setFocusTarget] = useState<number | null>(
    restored?.returnFocus ? restored.selectedIssueId : null,
  )
  const returnFocusRef = useRef<{ issueId: number; pagesLoaded: number } | null>(
    restored?.returnFocus && restored.selectedIssueId != null
      ? { issueId: restored.selectedIssueId, pagesLoaded: restored.pagesLoaded }
      : null,
  )
  const restorePagesRef = useRef(restored?.pagesLoaded ?? 1)
  const linkRefs = useRef(new Map<number, HTMLAnchorElement>())

  useEffect(() => {
    const handle = setTimeout(() => setQ(draft.trim()), 300)
    return () => clearTimeout(handle)
  }, [draft])

  const filters: LibrarySearchKeyOptions = useMemo(
    () => ({ q, scope, ...selection }),
    [q, scope, selection],
  )
  const active = hasLibraryFilters(filters)
  const activeCount = countActiveFilters(selection, q)
  const facets = useLibraryFacets(open ? q : undefined, open)
  const results = useLibrarySearch(filters, open)
  const pageCount = results.data?.pages.length ?? 1

  const groups = useMemo(() => {
    const byKind = new Map<string, LibraryFacetsResponse['groups'][number]>()
    for (const group of facets.data?.groups ?? []) byKind.set(group.kind, group)
    const ordered = GROUP_ORDER.flatMap((kind) => {
      const group = byKind.get(kind)
      return group ? [group] : []
    })
    // A future server facet kind stays visible instead of disappearing; it is
    // rendered read-only because only the known kinds have a filter parameter.
    for (const group of facets.data?.groups ?? []) {
      if (!GROUP_ORDER.includes(group.kind)) ordered.push(group)
    }
    return ordered
  }, [facets.data])

  /** One stable, server-ordered result list across every loaded page. */
  const items = useMemo(() => {
    const seen = new Set<number>()
    const ordered: SearchItem[] = []
    for (const page of results.data?.pages ?? []) {
      for (const item of page.items) {
        if (seen.has(item.issue_id)) continue
        seen.add(item.issue_id)
        ordered.push(item)
      }
    }
    return ordered
  }, [results.data])

  // Persist only browse inputs and the row the reader last opened. Roll's own
  // browser state lives under different keys and is never read or written here.
  useEffect(() => {
    writeStoredState({
      open,
      draft,
      scope,
      selection,
      selectedIssueId,
      pagesLoaded: pageCount,
      returnFocus: returnFocusRef.current != null,
    })
  }, [open, draft, scope, selection, selectedIssueId, pageCount, focusTarget])

  // Re-open just enough pages for the restored row before handing back focus.
  useEffect(() => {
    if (focusTarget == null) return
    if (items.some((item) => item.issue_id === focusTarget)) return
    if (!results.hasNextPage || results.isFetchingNextPage) return
    if ((results.data?.pages.length ?? 0) >= restorePagesRef.current) return
    void results.fetchNextPage()
  }, [
    focusTarget,
    items,
    results.hasNextPage,
    results.isFetchingNextPage,
    results.data?.pages.length,
    results.fetchNextPage,
  ])

  // Return keyboard focus to the exact row that opened the details view.
  useEffect(() => {
    if (focusTarget == null) return
    if (!items.some((item) => item.issue_id === focusTarget)) return
    const link = linkRefs.current.get(focusTarget)
    if (!link) return
    link.focus()
    setSelectedIssueId(focusTarget)
    returnFocusRef.current = null
    setFocusTarget(null)
  }, [focusTarget, items])

  const resetReturnFocus = useCallback(() => {
    returnFocusRef.current = null
    restorePagesRef.current = 1
    setFocusTarget(null)
    setSelectedIssueId(null)
  }, [])

  const clear = () => {
    setDraft('')
    setQ('')
    setSelection({})
    resetReturnFocus()
  }

  const toggle = (param: keyof Selection, value: string) => {
    setSelection((current) => ({
      ...current,
      [param]: toggleValue(current[param], value),
    }))
    resetReturnFocus()
  }

  const rememberOpen = (item: SearchItem) => {
    returnFocusRef.current = { issueId: item.issue_id, pagesLoaded: pageCount }
    restorePagesRef.current = pageCount
    setSelectedIssueId(item.issue_id)
    // Write synchronously so the marker survives an immediate route change.
    writeStoredState({
      open,
      draft,
      scope,
      selection,
      selectedIssueId: item.issue_id,
      pagesLoaded: pageCount,
      returnFocus: true,
    })
  }

  return (
    <section className="min-w-0 px-2" aria-label="Find comics">
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
        className="h-10 px-4 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        data-testid="library-search-toggle"
      >
        {open ? 'Hide filters' : 'Find comics'}
      </button>

      {open && (
        <div className="surface-panel mt-3 min-w-0 space-y-4 rounded-xl p-3 md:p-4">
          <div className="flex flex-col gap-3 md:flex-row md:items-center">
            <label className="min-w-0 flex-1">
              <span className="block text-sm font-medium text-[var(--theme-text-primary)]">
                Search titles and issues
              </span>
              <input
                type="search"
                value={draft}
                onChange={(event) => {
                  setDraft(event.target.value)
                  resetReturnFocus()
                }}
                placeholder="Series or issue number"
                className="mt-1 w-full min-w-0 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-3 py-2 text-base text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                data-testid="library-search-input"
              />
            </label>
            <div className="flex shrink-0 gap-2" role="group" aria-label="Search scope">
              {(['library', 'queue'] as const).map((value) => (
                <button
                  key={value}
                  type="button"
                  onClick={() => {
                    setScope(value)
                    resetReturnFocus()
                  }}
                  aria-pressed={scope === value}
                  className={`h-10 px-3 rounded-lg border text-sm font-bold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
                    scope === value
                      ? 'border-[var(--theme-primary-action)] bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)]'
                      : 'border-[var(--theme-border)] text-[var(--theme-text-muted)]'
                  }`}
                >
                  {value === 'library' ? 'Library' : 'Queue'}
                </button>
              ))}
            </div>
          </div>

          {facets.isError && (
            <p role="alert" className="text-sm text-[var(--theme-error)]">
              Could not load filters.{' '}
              <button
                type="button"
                onClick={() => void facets.refetch()}
                className="underline font-bold"
              >
                Retry
              </button>
            </p>
          )}

          <div className="grid min-w-0 gap-4 lg:grid-cols-5">
            <div
              className="min-w-0 space-y-4 lg:col-span-2"
              data-testid="library-search-filters"
            >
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
                      onClick={clear}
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
                                onClick={() => toggle(param, value.value)}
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

            <div
              className="min-w-0 space-y-2 border-t border-[var(--theme-border)] pt-3 lg:col-span-3 lg:border-l lg:border-t-0 lg:pl-4 lg:pt-0"
              data-testid="library-search-results"
            >
              <div className="flex min-h-8 items-center justify-between gap-2">
                <h2 className="text-base font-bold text-[var(--theme-text-primary)]">Matches</h2>
                {items.length > 0 && (
                  <span className="text-xs text-[var(--theme-text-muted)]">
                    {items.length} loaded
                  </span>
                )}
              </div>

              {results.isError && (
                <p role="alert" className="text-sm text-[var(--theme-error)]">
                  Search failed.{' '}
                  <button
                    type="button"
                    onClick={() => void results.refetch()}
                    className="underline font-bold"
                  >
                    Retry
                  </button>
                </p>
              )}

              {results.isPending && items.length === 0 && (
                <p className="text-sm text-[var(--theme-text-muted)]">Searching…</p>
              )}

              {items.length === 0 && results.isSuccess && !results.isError && (
                active ? (
                  <p
                    className="text-sm text-[var(--theme-text-muted)]"
                    data-testid="library-search-empty"
                  >
                    No owned comics match. Try clearing a facet or searching a different title.
                  </p>
                ) : (
                  <p
                    className="text-sm text-[var(--theme-text-muted)]"
                    data-testid="library-search-empty-collection"
                  >
                    No owned comics in your {scope === 'queue' ? 'Queue' : 'library'} yet.
                  </p>
                )
              )}

              {items.length > 0 && (
                <ul className="divide-y divide-[var(--theme-border)]">
                  {items.map((item) => {
                    const selected = selectedIssueId === item.issue_id
                    const metadata = [
                      ...item.facets.map((facet) => facet.name),
                      ...item.effective_tags.map((tag) => tag.name),
                    ]
                    return (
                      <li
                        key={item.issue_id}
                        data-testid="library-search-result"
                        data-issue-id={item.issue_id}
                        aria-current={selected ? 'true' : undefined}
                        className={`flex min-w-0 items-start gap-3 rounded-lg px-1 py-2 ${
                          selected ? 'bg-[var(--theme-bg-hover)]' : ''
                        }`}
                      >
                        <ComicIssueCover
                          coverImageUrl={item.image_url ?? null}
                          issueId={item.issue_id}
                          threadTitle={item.thread_title}
                          issueNumber={item.issue_number}
                          variant="compact"
                          frameClassName="w-10 sm:w-12"
                        />
                        <div className="min-w-0 flex-1">
                          <Link
                            to={`/thread/${item.thread_id}`}
                            ref={(node) => {
                              if (node) linkRefs.current.set(item.issue_id, node)
                              else linkRefs.current.delete(item.issue_id)
                            }}
                            onClick={() => rememberOpen(item)}
                            className="block min-w-0 break-words text-sm font-bold text-[var(--theme-text-primary)] hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                          >
                            {item.thread_title}{' '}
                            <span className="text-[var(--theme-comic-accent)]">
                              #{item.issue_number}
                            </span>
                          </Link>
                          {metadata.length > 0 && (
                            <p className="mt-0.5 break-words text-xs text-[var(--theme-text-muted)]">
                              {metadata.join(' · ')}
                            </p>
                          )}
                        </div>
                      </li>
                    )
                  })}
                </ul>
              )}

              {results.hasNextPage && (
                <button
                  type="button"
                  onClick={() => void results.fetchNextPage()}
                  disabled={results.isFetchingNextPage}
                  className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-primary-action)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  data-testid="library-search-load-more"
                >
                  {results.isFetchingNextPage ? 'Loading…' : 'Load more'}
                </button>
              )}
            </div>
          </div>
        </div>
      )}
    </section>
  )
}
