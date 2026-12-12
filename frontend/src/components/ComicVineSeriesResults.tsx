import ImageWithLoading from './ImageWithLoading'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import type {
  ComicVineDiscoveryExplanation,
  ComicVineSeriesResult,
} from '../services/api-comicvine'
import {
  seriesAccessibleName,
  seriesMetaText,
  type SeriesPagination,
} from '../utils/comicVineSeriesSearch'

interface ComicVineDiscoveryNoticeProps {
  discovery: ComicVineDiscoveryExplanation | null
  seriesResults: ComicVineSeriesResult[]
}

/**
 * Reader-facing discovery explanation and ranking hint (#6348).
 *
 * The reason and next steps appear only when the backend could not settle on a
 * safe top candidate; the ranking hint appears whenever evidence ranks any row,
 * so a deliberate lower-ranked choice stays possible.
 */
export function ComicVineDiscoveryNotice({
  discovery,
  seriesResults,
}: ComicVineDiscoveryNoticeProps) {
  return (
    <>
      {discovery?.reason && (
        <div
          role="status"
          data-testid="comicvine-discovery-explanation"
          className="rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)]/60 p-3 text-sm text-[var(--theme-text-primary)] space-y-1"
        >
          <p className="font-bold">{discovery.reason}</p>
          {discovery.next_steps.length > 0 && (
            <ul className="list-disc pl-5 text-xs text-[var(--theme-text-muted)] space-y-0.5">
              {discovery.next_steps.map((step) => (
                <li key={step}>{step}</li>
              ))}
            </ul>
          )}
        </div>
      )}
      {discovery?.ranked && seriesResults.some((series) => series.rank != null) && (
        <p
          data-testid="comicvine-discovery-ranked"
          className="text-xs text-[var(--theme-text-muted)]"
        >
          Ranked by evidence from this issue&apos;s confirmed context. You can still choose a
          lower-ranked series deliberately.
        </p>
      )}
    </>
  )
}

/** Rank badge and evidence tokens for one ranked candidate (#6348). */
export function ComicVineSeriesEvidence({
  series,
}: {
  series: ComicVineSeriesResult
}) {
  if (series.rank == null && (series.evidence?.length ?? 0) === 0) return null
  return (
    <div className="mt-1">
      {series.rank != null && (
        <div className="flex flex-wrap items-center gap-1.5">
          <span
            data-testid="comicvine-series-rank"
            className="rounded px-1.5 py-0.5 text-xs font-bold text-[var(--theme-text-primary)] bg-[var(--theme-comic-accent)]/20"
          >
            #{series.rank} match
          </span>
          {series.match_score != null && (
            <span className="text-xs text-[var(--theme-text-muted)]">
              {Math.round(series.match_score * 100)}% evidence score
            </span>
          )}
        </div>
      )}
      {(series.evidence?.length ?? 0) > 0 && (
        <ul
          data-testid="comicvine-series-evidence"
          className="mt-1 space-y-0.5 text-xs text-[var(--theme-text-muted)]"
        >
          {series.evidence!.slice(0, 4).map((token) => (
            <li key={token}>{token}</li>
          ))}
        </ul>
      )}
    </div>
  )
}

/** Why a previously selected series was a candidate (#6348). */
export function ComicVineSelectedSeriesEvidence({
  series,
}: {
  series: ComicVineSeriesResult
}) {
  if ((series.evidence?.length ?? 0) === 0) return null
  return (
    <p
      data-testid="comicvine-selected-series-evidence"
      className="text-xs text-[var(--theme-text-muted)]"
    >
      Why this series: {series.evidence!.join('; ')}
    </p>
  )
}

interface ComicVineSeriesResultsProps {
  seriesResults: ComicVineSeriesResult[]
  pagination: SeriesPagination
  searchLoading: boolean
  onSelectSeries: (series: ComicVineSeriesResult) => void
  onLoadMore: () => void
}

/** Ranked provider volume list with evidence and paging (#6348). */
export default function ComicVineSeriesResults({
  seriesResults,
  pagination,
  searchLoading,
  onSelectSeries,
  onLoadMore,
}: ComicVineSeriesResultsProps) {
  if (seriesResults.length === 0) return null
  return (
    <div className="space-y-2 max-h-96 overflow-y-auto overscroll-contain">
      {seriesResults.map((series) => (
        <button
          key={series.comicvine_volume_id}
          type="button"
          onClick={() => onSelectSeries(series)}
          aria-label={seriesAccessibleName(series)}
          className="w-full text-left p-3 rounded-xl bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition group"
        >
          <div className="flex items-start gap-3">
            {series.image_url && (
              <ImageWithLoading
                src={coverUrlForDisplay(series.image_url, 'compact') ?? ''}
                alt=""
                className="w-10 h-14 object-cover rounded-lg shrink-0"
              />
            )}
            <div className="min-w-0 flex-1">
              <p className="text-sm font-bold text-[var(--theme-text-primary)] group-hover:text-[var(--theme-comic-accent)] transition truncate">
                {series.name}
              </p>
              <p className="text-sm font-medium text-[var(--theme-text-primary)]">
                {seriesMetaText(series)}
              </p>
              <ComicVineSeriesEvidence series={series} />
            </div>
          </div>
        </button>
      ))}
      {pagination.hasMore && pagination.nextOffset !== null && (
        <button
          type="button"
          onClick={onLoadMore}
          disabled={searchLoading}
          data-testid="comicvine-load-more"
          className="w-full min-h-11 rounded-xl px-4 text-sm font-bold text-[var(--theme-text-primary)] bg-[var(--theme-bg-panel)]/50 border border-[var(--theme-border)]/50 hover:border-[var(--theme-comic-accent)]/50 hover:bg-[var(--theme-bg-hover)] transition disabled:opacity-50"
        >
          {searchLoading ? 'Loading...' : 'Load more'}
        </button>
      )}
    </div>
  )
}
