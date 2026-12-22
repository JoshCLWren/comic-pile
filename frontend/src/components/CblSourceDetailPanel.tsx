import { useMemo, useState } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { useQuery } from '@tanstack/react-query'
import { useInfiniteCollection } from '../pagination/useInfiniteCollection'
import {
  cblSourcesApi,
  type CBLSourceEntryDetail,
  type CBLSourceListDetail,
} from '../services/api-cbl-sources'
import { queryKeys } from '../query/queryKeys'
import { CblSourceRelationships } from './CblSourceRelationships'
import AddToComicPileDialog from './AddToComicPileDialog'
import ComicIssueMappingAction from './ComicIssueMappingAction'
import CompactIssueCardTrigger from './CompactIssueCardTrigger'
import { indexIssueCards, useIssueCards } from '../hooks/useIssueCards'
import { catalogSourceTitle, displayCblRepository, displayCblSourcePath } from '../utils/cblSourceDisplay'
import DataSourceCredit, { comicVineSource } from './DataSourceCredit'
import {
  cblEntryYear,
  cblSourceParticipation,
  cblSourceScope,
} from '../utils/cblSourceCatalog'
import { isObject, isString, type JsonRecord } from '../utils/runtimeChecks'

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

/** Canonical owned issue id only when the preview resolved a real Issue row. */
function ownedIssueIdOf(resolvedIssueId: number | null | undefined): number | null {
  return resolvedIssueId != null && Number.isInteger(resolvedIssueId) && resolvedIssueId > 0
    ? resolvedIssueId
    : null
}

/**
 * Read the reader's return destination from the router state.
 *
 * @param state - Parsed router location state supplied by the comparison list.
 * @returns The return path and its human label.
 */
function backDestination(state: JsonRecord | null): CblBackDestination {
  const path = isString(state?.from) && state.from ? state.from : '/cbl-sources'
  const label = isString(state?.label) && state.label ? state.label : 'CBL sources'
  return { path, label }
}

/**
 * Show one shared CBL source list with its ordered source occurrences.
 *
 * The panel never adopts a source. Each occurrence keeps its original position
 * and its exact Comic Vine issue and volume identities so a reader can tell
 * same-titled volumes apart, and each row gets exactly one treatment:
 *
 * - a position the reader already owns resolves to a canonical issue id by the
 *   read-only adoption preview and renders the shared covered issue card;
 * - a source-only occurrence with a Comic Vine identity gets the reused
 *   provider-only Add to ComicPile flow, never a fabricated owned action;
 * - an occurrence with no resolvable identity stays a plain reference.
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
      // `entries_offset` is an inclusive position bound now, not a row count.
      // The next page starts after the last served unique position.
      const last = lastPage.entries.at(-1)
      return last && lastPage.entries.length >= PAGE_SIZE ? last.position + 1 : undefined
    },
    selectPage: (page) => page.entries,
  })

  // Ownership evidence comes from the same read-only adoption preview the CBL
  // browser caches for this source, so a deep link shares one request with the
  // page instead of asking per row. It never mutates list membership or state.
  const previewQuery = useQuery({
    queryKey: queryKeys.cblSources.preview(listId),
    queryFn: () => cblSourcesApi.preview(listId),
    enabled: Number.isInteger(listId) && listId > 0,
    staleTime: 5 * 60 * 1000,
    gcTime: 10 * 60 * 1000,
  })

  const ownedIssueByPosition = useMemo(() => {
    const byPosition = new Map<number, number>()
    for (const entry of previewQuery.data?.entries ?? []) {
      // Only a preview row resolved to an existing owned Issue may claim a
      // shared card; missing, ambiguous and excluded rows stay source-only.
      if (entry.adoption_class !== 'existing') continue
      const issueId = ownedIssueIdOf(entry.resolved_issue_id ?? entry.canonical_issue_id)
      if (issueId != null) byPosition.set(entry.cbl_position, issueId)
    }
    return byPosition
  }, [previewQuery.data])

  const pages = useMemo(() => detailQuery.data?.pages ?? [], [detailQuery.data])
  const detail = pages[0] ?? null
  const entries = useMemo(() => pages.flatMap((page) => page.entries), [pages])
  const visibleOwnedIssueIds = useMemo(
    () =>
      entries.flatMap((entry) => {
        const issueId = ownedIssueByPosition.get(entry.position)
        return issueId != null ? [issueId] : []
      }),
    [entries, ownedIssueByPosition],
  )
  // One bounded batch for every resolved row on the visible page; a source-only
  // row contributes no id and therefore no request.
  const ownedCards = useIssueCards(visibleOwnedIssueIds, { enabled: previewQuery.isSuccess })
  const ownedCardsByIssue = useMemo(() => indexIssueCards(ownedCards.data), [ownedCards.data])

  const [addTarget, setAddTarget] = useState<CBLSourceEntryDetail | null>(null)

  const handleAdded = () => {
    setAddTarget(null)
    // The imported issue now resolves this position. Refetching the shared
    // read-only preview swaps this row's Add affordance for the shared card
    // without rewriting the reader's checklist decisions.
    void previewQuery.refetch()
  }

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

  const titleParts = catalogSourceTitle(detail?.name, detail?.source_path ?? '')
  const title = titleParts.title || 'CBL source'
  const shown = entries.length
  const previewData = previewQuery.data ?? null
  const scope = previewData ? cblSourceScope(previewData) : null
  const participation = previewData ? cblSourceParticipation(previewData) : null
  const meta = [
    titleParts.context || null,
    displayCblRepository(detail?.source_repository ?? '') ?? 'Shared CBL source',
    `${detail?.entries_total ?? 0} positions`,
    scope && scope.seriesCount > 0 ? `${scope.seriesCount} series` : null,
    scope?.years ?? null,
  ].filter(Boolean)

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
            {meta.join(' · ')}
          </p>
          {participation && participation.ownedCount > 0 && (
            <p
              data-testid="cbl-detail-progress"
              className="text-xs text-[var(--theme-text-muted)]"
            >
              <span className="font-bold tabular-nums text-[var(--theme-text-primary)]">
                {participation.ownedCount}
              </span>{' '}
              of {participation.totalPositions}{' '}
              {participation.totalPositions === 1 ? 'position' : 'positions'} already in
              ComicPile
              {participation.readCount > 0 ? ` · ${participation.readCount} read` : ''}
            </p>
          )}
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

      {previewQuery.isError && (
        <div
          className="flex flex-wrap items-center gap-2 rounded-xl border border-[var(--theme-border)] p-2 text-xs text-[var(--theme-text-muted)]"
          data-testid="cbl-source-actions-unavailable"
        >
          <span>
            Issue actions are unavailable for this source right now, so its entries are shown
            as references only.
          </span>
          <button
            type="button"
            onClick={() => void previewQuery.refetch()}
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
          >
            Retry
          </button>
        </div>
      )}

      <DataSourceCredit className="mb-2" sources={[comicVineSource()]} />
      <CblSourceRelationships sourceId={listId} />

      <ol className="max-h-96 space-y-1 overflow-y-auto text-xs text-[var(--theme-text-muted)]">
        {entries.map((entry) => {
          const ownedIssueId = ownedIssueByPosition.get(entry.position) ?? null
          const ownedCard = ownedIssueId != null
            ? ownedCardsByIssue.get(ownedIssueId) ?? null
            : null
          const providerOnlyId = entry.comicvine_issue_id?.trim() || null
          const isSourceOnly = ownedIssueId == null && providerOnlyId != null
          const year = cblEntryYear(entry)
          return (
            <li
              key={`${entry.position}-${entry.comicvine_issue_id}`}
              data-testid={`cbl-source-entry-${entry.position}`}
              className="flex flex-wrap items-center gap-2"
            >
              <span className="w-8 shrink-0 text-right tabular-nums text-[var(--theme-text-dim)]">
                {entry.position}
              </span>
              <span className="min-w-0 font-semibold text-[var(--theme-text-primary)]">
                {entry.series_name} #{entry.issue_number}
                {year != null && (
                  <span className="ml-1.5 text-[11px] font-normal tabular-nums text-[var(--theme-text-dim)]">
                    {year}
                  </span>
                )}
              </span>
              <details className="min-w-0">
                <summary className="cursor-pointer text-xs font-bold text-[var(--theme-text-muted)]">
                  Issue details
                </summary>
                <div className="mt-2 space-y-1 text-xs text-[var(--theme-text-dim)]">
                  {entry.comicvine_issue_id && (
                    <p className="tabular-nums">ComicVine issue {entry.comicvine_issue_id}</p>
                  )}
                  {entry.comicvine_volume_id && (
                    <p className="tabular-nums">vol {entry.comicvine_volume_id}</p>
                  )}
                </div>
              </details>
              {ownedIssueId != null && (
                <div data-testid={`cbl-source-owned-${entry.position}`}>
                  <CompactIssueCardTrigger
                    issueId={ownedIssueId}
                    threadTitle={entry.series_name}
                    issueNumber={entry.issue_number}
                    card={ownedCard}
                    hideTitle
                  />
                </div>
              )}
              {isSourceOnly && previewQuery.isSuccess && (
                <ComicIssueMappingAction
                  issueId={null}
                  isOwned={false}
                  threadTitle={entry.series_name}
                  issueNumber={entry.issue_number}
                  onAddToLibrary={() => setAddTarget(entry)}
                />
              )}
            </li>
          )
        })}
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

      {/* Mounted only while a source-only row asks to import: the read-only
          default view carries no dialog machinery and no toast dependency. */}
      {addTarget != null && (
        <AddToComicPileDialog
          isOpen
          seriesName={addTarget.series_name}
          volumeYear={addTarget.volume_year}
          issueNumber={addTarget.issue_number}
          comicvineIssueId={addTarget.comicvine_issue_id ?? ''}
          comicvineVolumeId={addTarget.comicvine_volume_id}
          imageUrl={null}
          onClose={() => setAddTarget(null)}
          onAdded={handleAdded}
        />
      )}
    </section>
  )
}

export default CblSourceDetailPanel
