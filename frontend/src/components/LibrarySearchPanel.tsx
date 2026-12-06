import { useEffect, useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import ImageWithLoading from './ImageWithLoading'
import { hasLibraryFilters, useLibraryFacets, useLibrarySearch } from '../hooks/useLibrarySearch'
import type { LibrarySearchKeyOptions } from '../query/librarySearchKeys'
import type { LibraryFacetsResponse } from '../services/api-library-search'

type Selection = Pick<
  LibrarySearchKeyOptions,
  'tag' | 'character' | 'team' | 'creator' | 'story_arc'
>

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

interface LibrarySearchPanelProps {
  /** Initial scope; the Queue page starts focused on queued series. */
  initialScope?: 'library' | 'queue'
}

/**
 * Read-only library/Queue discovery panel (#5959).
 *
 * Provider metadata facets and the reader's editable tags are shown in
 * separate groups. Every filter is resolved on the server with one bounded
 * statement per request and a keyset cursor; this panel never calls a provider
 * from a card and never writes Roll eligibility. Values are never rewritten:
 * the cover URL rendered here is the provider CDN URL copied by the server.
 */
export default function LibrarySearchPanel({
  initialScope = 'library',
}: LibrarySearchPanelProps) {
  const [open, setOpen] = useState(false)
  const [draft, setDraft] = useState('')
  const [q, setQ] = useState('')
  const [scope, setScope] = useState<'library' | 'queue'>(initialScope)
  const [selection, setSelection] = useState<Selection>({})

  useEffect(() => {
    const handle = setTimeout(() => setQ(draft.trim()), 300)
    return () => clearTimeout(handle)
  }, [draft])

  const filters: LibrarySearchKeyOptions = useMemo(
    () => ({ q, scope, ...selection }),
    [q, scope, selection],
  )
  const active = hasLibraryFilters(filters)
  const facets = useLibraryFacets(open ? q : undefined, open)
  const results = useLibrarySearch(filters, open && active)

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

  const clear = () => {
    setDraft('')
    setQ('')
    setSelection({})
  }

  const toggle = (param: keyof Selection, value: string) => {
    setSelection((current) => ({
      ...current,
      [param]: toggleValue(current[param], value),
    }))
  }

  return (
    <section className="px-2" aria-label="Find comics">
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
        <div className="surface-panel mt-3 space-y-4 rounded-xl p-3 md:p-4">
          <div className="flex flex-col gap-3 md:flex-row md:items-center">
            <label className="min-w-0 flex-1">
              <span className="block text-sm font-medium text-[var(--theme-text-primary)]">
                Search titles and issues
              </span>
              <input
                type="search"
                value={draft}
                onChange={(event) => setDraft(event.target.value)}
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
                  onClick={() => setScope(value)}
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

          {groups.map((group) => (
            <div key={group.kind} className="space-y-2">
              <h3 className="text-base font-bold text-[var(--theme-text-primary)]">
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

          {active && (
            <div className="space-y-2 border-t border-[var(--theme-border)] pt-3">
              <div className="flex items-center justify-between gap-2">
                <h3 className="text-base font-bold text-[var(--theme-text-primary)]">Matches</h3>
                <button
                  type="button"
                  onClick={clear}
                  className="min-h-10 px-3 rounded-lg text-sm font-bold text-[var(--theme-primary-action)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                  data-testid="library-search-clear"
                >
                  Clear filters
                </button>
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
              {results.isPending && (
                <p className="text-sm text-[var(--theme-text-muted)]">Searching…</p>
              )}
              {results.data?.items.length === 0 && (
                <p className="text-sm text-[var(--theme-text-muted)]" data-testid="library-search-empty">
                  No comics match these filters. Try clearing a facet or searching a different title.
                </p>
              )}
              {results.data && results.data.items.length > 0 && (
                <ul className="divide-y divide-[var(--theme-border)]">
                  {results.data.items.map((item) => (
                    <li key={item.issue_id} className="flex items-center gap-3 py-2">
                      {item.image_url && (
                        <ImageWithLoading
                          src={item.image_url}
                          alt=""
                          className="h-12 w-12 shrink-0 rounded object-cover"
                        />
                      )}
                      <div className="min-w-0 flex-1">
                        <Link
                          to={`/thread/${item.thread_id}`}
                          className="block truncate text-sm font-bold text-[var(--theme-text-primary)] hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                        >
                          {item.thread_title} #{item.issue_number}
                        </Link>
                        <p className="truncate text-xs text-[var(--theme-text-muted)]">
                          {item.facets.map((facet) => facet.name).join(' · ')}
                          {item.effective_tags.length > 0 &&
                            ` · ${item.effective_tags.map((tag) => tag.name).join(', ')}`}
                        </p>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  )
}
