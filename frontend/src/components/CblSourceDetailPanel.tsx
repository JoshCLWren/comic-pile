import { useState } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import {
  cblSourcesApi,
  type CBLSourceEntryDetail,
  type CBLSourceListDetail,
} from '../services/api-cbl-sources'
import { queryKeys } from '../query/queryKeys'
import { displayCblRepository, displayCblSourcePath, displayCblSourceTitle } from '../utils/cblSourceDisplay'
import { isObject, isString, type JsonRecord } from '../utils/runtimeChecks'
import AddToComicPileDialog from './AddToComicPileDialog'
import { ToastProvider } from '../contexts/ToastProvider'

/** One bounded page of source occurrences. */
const PAGE_SIZE = 200

interface CblSourceDetailPanelProps {
  /** CBL source list ID taken from the `list` query parameter. */
  listId: number
  /**
   * Explicit return path for an in-page preview. When omitted, the panel uses
   * the router state supplied by the surface that linked here.
   */
  backHref?: string
  /** Label for the explicit return path; defaults to the router-state label. */
  backLabel?: string
}

/** Return path and label for the surface that opened this source detail. */
interface CblBackDestination {
  path: string
  label: string
}

/**
 * Read the reader's return destination from the router state.
 *
 * @param state - Parsed router location state supplied by the comparison list.
 * @returns The return path and its human label.
 */
function backDestination(state: JsonRecord | null): CblBackDestination {
  const path = isString(state?.from) && state.from ? state.from : '/continuity-plans'
  const label = isString(state?.label) && state.label ? state.label : 'Reading Plans'
  return { path, label }
}

/**
 * Show one shared CBL source list with its ordered source occurrences.
 *
 * The panel is read-only shared-catalog evidence: it never adopts a source and
 * never reports reader-owned state. Every occurrence keeps its original
 * position and its exact Comic Vine issue and volume identities so a reader can
 * tell same-titled volumes apart.
 *
 * @param props - The source list to show.
 * @returns The source detail panel.
 */
export function CblSourceDetailPanel({
  listId,
  backHref,
  backLabel,
}: CblSourceDetailPanelProps) {
  const location = useLocation()
  const [addEntry, setAddEntry] = useState<CBLSourceEntryDetail | null>(null)
  const routerBack = backDestination(isObject(location.state) ? location.state : null)
  const back: CblBackDestination = backHref
    ? { path: backHref, label: backLabel ?? 'CBL results' }
    : routerBack
  const detailQuery = useInfiniteCollection<CBLSourceEntryDetail, CBLSourceListDetail, number>({
    queryKey: queryKeys.cblSources.detail(listId, PAGE_SIZE),
    queryFn: ({ pageParam }) =>
      cblSourcesApi.detail(listId, { offset: pageParam, limit: PAGE_SIZE }),
    initialPageParam: 0,
    getNextPageParam: (lastPage) => {
      const nextOffset = lastPage.entries_offset + lastPage.entries.length
      return nextOffset < lastPage.entries_total ? nextOffset : undefined
    },
    selectPage: (page) => page.entries,
  })

  if (detailQuery.isPending) {
    return (
      <section
        className="space-y-2 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
        aria-label="CBL source detail"
      >
        <p className="text-sm text-[var(--theme-text-muted)]">Loading source detail…</p>
      </section>
    )
  }

  if (detailQuery.isError) {
    return (
      <section
        className="space-y-2 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
        aria-label="CBL source detail"
      >
        <p role="alert" className="text-sm text-[var(--theme-danger)]">
          Unable to load this CBL source.
        </p>
        <button
          type="button"
          onClick={() => void detailQuery.refetch()}
          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
        >
          Retry
        </button>
      </section>
    )
  }

  const pages = detailQuery.data?.pages ?? []
  const detail = pages[0] ?? null
  const title = displayCblSourceTitle(detail?.name, detail?.source_path ?? '') ?? 'CBL source'
  const entries = pages.flatMap((page) => page.entries)
  const shown = entries.length

  return (
    <section
      className="space-y-3 rounded-2xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
      aria-label="CBL source detail"
      data-testid="cbl-source-detail"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="space-y-1">
          <h2 className="text-base font-black text-[var(--theme-text-primary)]">{title}</h2>
          <p className="text-xs text-[var(--theme-text-muted)]">
            {displayCblRepository(detail?.source_repository ?? '') ?? 'Shared CBL source'} ·{' '}
            {detail?.entries_total ?? 0} positions
          </p>
          {/*
           * Provenance stays out of the default view (#4171): the raw `.cbl`
           * path and revision are reader-noise until the reader opens
           * "Source details", matching the adoption preview in the browser.
           */}
          <details>
            <summary className="cursor-pointer text-xs font-bold text-[var(--theme-text-muted)]">
              Source details
            </summary>
            <div className="mt-2 space-y-1 text-xs text-[var(--theme-text-dim)]">
              {displayCblSourcePath(detail?.source_path ?? '') && (
                <p>{displayCblSourcePath(detail?.source_path ?? '')}</p>
              )}
              {detail?.revision_sha && <p>Revision {detail.revision_sha.slice(0, 8)}</p>}
            </div>
          </details>
        </div>
        <Link
          to={back.path}
          className="inline-flex min-h-9 items-center text-xs font-bold text-[var(--theme-continuity-accent)] hover:text-[var(--theme-text-primary)]"
        >
          Back to {back.label}
        </Link>
      </div>

      <ol className="max-h-96 space-y-1 overflow-y-auto text-xs text-[var(--theme-text-muted)]">
        {entries.map((entry) => (
          <li
            key={`${entry.position}-${entry.comicvine_issue_id}`}
            className="flex flex-wrap items-baseline gap-2"
          >
            <span className="w-8 shrink-0 text-right font-mono text-[var(--theme-text-dim)]">
              {entry.position}
            </span>
            <span className="font-semibold text-[var(--theme-text-primary)]">
              {entry.series_name} #{entry.issue_number}
            </span>
            <span className="font-mono text-[var(--theme-text-dim)]">
              {entry.comicvine_issue_id}
            </span>
            {entry.comicvine_volume_id && (
              <span className="font-mono text-[var(--theme-text-dim)]">
                vol {entry.comicvine_volume_id}
              </span>
            )}
            {entry.comicvine_issue_id ? (
              <button
                type="button"
                onClick={() => setAddEntry(entry)}
                className="ml-auto min-h-9 rounded-lg border border-[var(--theme-border)] px-2 text-[10px] font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
              >
                Add to ComicPile
              </button>
            ) : null}
          </li>
        ))}
      </ol>

      {shown < (detail?.entries_total ?? 0) && (
        <button
          type="button"
          onClick={() => void detailQuery.fetchNextPage()}
          disabled={detailQuery.isFetchingNextPage}
          className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
        >
          Show more positions ({shown} of {detail?.entries_total ?? 0})
        </button>
      )}

      {addEntry != null && (
        <ToastProvider>
          <AddToComicPileDialog
            isOpen
            seriesName={addEntry.series_name}
            issueNumber={addEntry.issue_number}
            comicvineIssueId={addEntry.comicvine_issue_id ?? ''}
            imageUrl={null}
            onClose={() => setAddEntry(null)}
            onAdded={() => setAddEntry(null)}
          />
        </ToastProvider>
      )}
    </section>
  )
}

export default CblSourceDetailPanel
