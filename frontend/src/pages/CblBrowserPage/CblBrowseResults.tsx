import { Fragment } from 'react'
import { CblBrowsePagination } from '../../components/CblBrowsePagination'
import ImageWithLoading from '../../components/ImageWithLoading'
import type {
  CBLCatalogBrowsePage,
  CBLCatalogListItem,
  CBLSourceListDiscoveryItem,
} from '../../services/api-cbl-sources'
import { catalogSourceTitle } from '../../utils/cblSourceDisplay'
import { coverUrlForDisplay } from '../../utils/coverImageSource'
import { catalogTotalLabel } from '../../utils/cblCatalogBrowse'
import {
  FALLBACK_SOURCE_TITLE,
  folderTrail,
  sourceCountLabel,
  type CatalogErrorState,
} from './browseHelpers'

interface CblBrowseResultsProps {
  folder: string
  submittedQuery: string
  page: number
  browsePage: CBLCatalogBrowsePage | null
  browseIsPending: boolean
  browseIsPlaceholderData: boolean
  browseStale: boolean
  catalogError: CatalogErrorState | null
  isCommitting: boolean
  resultCountText: string
  catalogTotal: number
  settledBrowsePage: CBLCatalogBrowsePage | null
  firstShown: number
  lastShown: number
  resultCountPending: boolean
  onClearSearch: () => void
  onRecoverCatalog: () => void
  onOpenFolder: (path: string) => void
  onOpenSource: (source: CBLSourceListDiscoveryItem) => void
  onOpenPage: (page: number) => void
}

/** Earliest-to-latest declared publication years, never invented. */
function yearRangeLabel(
  yearStart: number | null | undefined,
  yearEnd: number | null | undefined,
): string | null {
  if (yearStart != null && yearEnd != null) return `${yearStart}–${yearEnd}`
  if (yearStart != null) return String(yearStart)
  if (yearEnd != null) return String(yearEnd)
  return null
}

/** Up to three distinct safe cover URLs, each shown once, never repeated to fill slots. */
function distinctCovers(
  covers: NonNullable<CBLCatalogListItem['preview_covers']> | undefined,
): { src: string; seriesName: string; issueNumber: string }[] {
  const seen = new Set<string>()
  const result: { src: string; seriesName: string; issueNumber: string }[] = []
  for (const cover of covers ?? []) {
    const src = coverUrlForDisplay(cover.cover_image_url, 'compact')
    if (src && !seen.has(src)) {
      seen.add(src)
      result.push({ src, seriesName: cover.series_name, issueNumber: cover.issue_number })
    }
  }
  return result.slice(0, 3)
}

/**
 * The catalog view: result count, search banner, load and error states,
 * breadcrumbs, child folders, source candidates, and pagination.
 */
export function CblBrowseResults({
  folder,
  submittedQuery,
  page,
  browsePage,
  browseIsPending,
  browseIsPlaceholderData,
  browseStale,
  catalogError,
  isCommitting,
  resultCountText,
  catalogTotal,
  settledBrowsePage,
  firstShown,
  lastShown,
  resultCountPending,
  onClearSearch,
  onRecoverCatalog,
  onOpenFolder,
  onOpenSource,
  onOpenPage,
}: CblBrowseResultsProps) {
  return (
    <>
      <p role="status" aria-live="polite" className="min-h-4 text-xs text-[var(--theme-text-muted)]" data-testid="cbl-result-count">{resultCountText}</p>

      {submittedQuery && (
        <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--theme-text-muted)]">
          <span>Searching all shared reading lists for “{submittedQuery}”.</span>
          <button
            type="button"
            onClick={onClearSearch}
            disabled={isCommitting}
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-2 font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
          >
            Clear search
          </button>
        </div>
      )}

      {/*
       * Global search ignores folder scope, so the server answers with root
       * breadcrumbs. Keep the folder the reader came from visible and clickable
       * instead of dropping that context until Clear.
       */}
      {submittedQuery && folder && (
        <nav aria-label="Shared reading list folder path" className="flex flex-wrap items-center gap-1 text-xs">
          {folderTrail(folder).map((crumb, index) => (
            <Fragment key={crumb.path || 'root'}>
              {index > 0 && (
                <span aria-hidden="true" className="text-[var(--theme-text-dim)]">
                  /
                </span>
              )}
              <button
                type="button"
                disabled={isCommitting}
                onClick={() => onOpenFolder(crumb.path)}
                className="min-h-9 rounded-lg px-2 font-bold text-[var(--theme-continuity-accent)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
              >
                {crumb.name}
              </button>
            </Fragment>
          ))}
          <span className="text-[var(--theme-text-dim)]">· search covers every folder</span>
        </nav>
      )}

      {catalogError && (
        <div role="alert" className="space-y-2 text-sm text-[var(--theme-error)]">
          <p>{catalogError.message}</p>
          <button
            type="button"
            onClick={onRecoverCatalog}
            className="min-h-9 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]"
          >
            {catalogError.recover === 'browse-root' ? 'Browse all shared reading lists' : 'Try again'}
          </button>
        </div>
      )}

      {browseIsPending && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">
          Loading the shared reading list catalog…
        </p>
      )}

      {/*
       * The search banner above already names the query; repeating it here
       * showed (and announced) the same sentence twice while loading.
       */}
      {browseStale && (
        <p role="status" className="text-sm text-[var(--theme-text-muted)]">
          {submittedQuery ? 'Loading matching source lists…' : 'Loading the shared reading list catalog…'}
        </p>
      )}

      {browsePage && !catalogError && !browseStale && (
        <div className="space-y-4" data-testid="cbl-browse-results">
          {browsePage.scope === 'folder' && !folder && catalogTotal > 0 && (
            <p
              role="status"
              data-testid="cbl-catalog-total"
              className="text-xs text-[var(--theme-text-muted)]"
            >
              {catalogTotalLabel(catalogTotal, browsePage.folders.length)}
            </p>
          )}

          {browsePage.scope === 'folder' && (
            <nav aria-label="Shared reading list folder path" className="flex flex-wrap items-center gap-1 text-xs">
              {browsePage.breadcrumbs.map((crumb, index) => {
                const isCurrent = index === browsePage.breadcrumbs.length - 1
                return (
                  <Fragment key={crumb.path || 'root'}>
                    {index > 0 && (
                      <span aria-hidden="true" className="text-[var(--theme-text-dim)]">
                        /
                      </span>
                    )}
                    <button
                      type="button"
                      disabled={isCommitting}
                      onClick={() => onOpenFolder(crumb.path)}
                      aria-current={isCurrent ? 'page' : undefined}
                      className={`min-h-9 rounded-lg px-2 font-bold disabled:opacity-50 ${
                        isCurrent
                          ? 'text-[var(--theme-text-primary)]'
                          : 'text-[var(--theme-continuity-accent)] hover:bg-[var(--theme-bg-hover)]'
                      }`}
                    >
                      {crumb.name}
                    </button>
                  </Fragment>
                )
              })}
            </nav>
          )}

          {browsePage.folders.length > 0 && (
            <ul className="grid gap-2 sm:grid-cols-2" aria-label="Shared reading list folders">
              {browsePage.folders.map((child) => (
                <li key={child.path}>
                  <button
                    type="button"
                    disabled={isCommitting || browseIsPlaceholderData}
                    onClick={() => onOpenFolder(child.path)}
                    className="w-full rounded-xl border border-[var(--theme-border)] p-3 text-left hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
                  >
                    <span className="block text-sm font-bold text-[var(--theme-text-primary)]">
                      {child.name}
                    </span>
                    <span className="mt-1 block text-xs text-[var(--theme-text-dim)]">
                      {sourceCountLabel(child.total_list_count)}
                      {child.direct_list_count !== child.total_list_count
                        ? ` · ${sourceCountLabel(child.direct_list_count)} here`
                        : ''}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          )}

          {browsePage.items.length > 0 && (
            <ul className="grid gap-2" aria-label="Shared reading list results">
              {browsePage.items.map((source) => {
                const parts = catalogSourceTitle(source.name, source.source_path)
                const title = parts.title || FALLBACK_SOURCE_TITLE
                const entryCount = source.entry_count ?? source.declared_issue_count
                const covers = distinctCovers(source.preview_covers)
                const meta = [
                  parts.context || null,
                  entryCount != null ? `${entryCount} issues` : null,
                  yearRangeLabel(source.year_start, source.year_end),
                ].filter(Boolean)
                return (
                  <li key={source.id}>
                    <button
                      type="button"
                      onClick={() => onOpenSource(source)}
                      disabled={isCommitting || browseIsPlaceholderData}
                      className="w-full rounded-xl border border-[var(--theme-border)] p-3 text-left hover:bg-[var(--theme-bg-hover)] disabled:opacity-50 focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] focus-visible:ring-offset-2"
                    >
                      <div className="flex flex-wrap items-start gap-3">
                        {covers.length > 0 && (
                          <ul
                            aria-label="Covers from this source list"
                            className="flex flex-wrap items-end gap-1.5 shrink-0"
                          >
                            {covers.map((cover) => (
                              <li key={cover.src}>
                                <div className="overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]">
                                  <ImageWithLoading
                                    src={cover.src}
                                    alt={`Cover for ${cover.seriesName} #${cover.issueNumber}`}
                                    width={44}
                                    height={66}
                                    loading="lazy"
                                    className="h-[66px] w-11 object-cover"
                                  />
                                </div>
                              </li>
                            ))}
                          </ul>
                        )}
                        <div className="min-w-0 flex-1">
                          <span className="block text-sm font-bold text-[var(--theme-text-primary)]">
                            {title}
                          </span>
                          {meta.length > 0 && (
                            <span className="mt-1 block text-xs text-[var(--theme-text-dim)]">
                              {meta.join(' · ')}
                            </span>
                          )}
                        </div>
                      </div>
                    </button>
                  </li>
                )
              })}
            </ul>
          )}

          {browsePage.items.length === 0 && browsePage.folders.length === 0 && (
            <p className="text-sm text-[var(--theme-text-muted)]">
              {browsePage.scope === 'search'
                ? 'No matching source lists found.'
                : browsePage.folder
                  ? 'No shared reading lists in this folder.'
                  : 'No shared reading lists are available yet.'}
            </p>
          )}

          {settledBrowsePage && settledBrowsePage.items.length === 0 && settledBrowsePage.total > 0 && (
            <p className="text-sm text-[var(--theme-text-muted)]">
              No sources on page {settledBrowsePage.page} of {Math.max(settledBrowsePage.total_pages, 1)}.
            </p>
          )}

          {browsePage.total > 0 && (
            <CblBrowsePagination
              settledBrowsePage={settledBrowsePage}
              firstShown={firstShown}
              lastShown={lastShown}
              resultCountPending={resultCountPending}
              requestedPage={page}
              isCommitting={isCommitting}
              onOpenPage={onOpenPage}
            />
          )}
        </div>
      )}
    </>
  )
}
