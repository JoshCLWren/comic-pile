import { useId, useState } from 'react'
import ImageWithLoading from '../ImageWithLoading'
import { coverUrlForDisplay } from '../../utils/coverImageSource'
import type { IssueCard } from '../../services/issueCardsApi'
import type { ReadingListReader as ReadingListView } from '../../services/api-custom-cbl'
import { ownedListTitle } from '../../utils/cblSourceDisplay'
import {
  buildTransitNeighborhood,
  transitStepIssueId,
  transitTrackHue,
  transitWindowOptions,
} from '../../utils/readingListTransit'

export interface TransitViewport {
  full: boolean
  anchor: number | null
}

interface ReadingListTransitMapProps {
  viewport?: TransitViewport
  onViewportChange?: (viewport: TransitViewport) => void
  view: ReadingListView
  cardsByIssue: ReadonlyMap<number, IssueCard>
  selectedIssueId: number | null
  onSelectIssue: (issueId: number) => void
  /**
   * Saved entries including any the caller omits from `view.entries`
   * (e.g. skipped entries). Stop positions are saved positions, so the
   * saved total is the range denominator. Defaults to the visible length.
   */
  totalEntryCount?: number
}

/**
 * The saved reading order drawn as transit tracks, with bounded navigation.
 *
 * The map is a presentation of the exact reader entries: it never shortens the
 * compact list, fetches no extra cards, and never invents a prerequisite. A
 * publishing-thread track groups stops by stable ComicPile thread id and keeps
 * one stable hue, while the authored positions keep the saved reading order
 * visible left to right. Range jumps only move the viewport.
 */
export function ReadingListTransitMap({
  viewport,
  onViewportChange,
  view,
  cardsByIssue,
  selectedIssueId,
  onSelectIssue,
  totalEntryCount,
}: ReadingListTransitMapProps) {
  const headingId = useId()
  const { title, context } = ownedListTitle(view)
  const [local, setLocal] = useState<TransitViewport>({ full: false, anchor: null })
  const { full, anchor } = viewport ?? local
  const changeViewport = onViewportChange ?? setLocal
  const entries = view.entries ?? []
  const bounded = buildTransitNeighborhood(entries, selectedIssueId, undefined, anchor, totalEntryCount)
  // The full route reuses the exact same projection with a window that covers
  // the whole saved list, so every position stays reachable without a new view.
  const routeFull = full && bounded.bounded
  const neighborhood = routeFull
    ? buildTransitNeighborhood(entries, selectedIssueId, Math.max(entries.length, 1), undefined, totalEntryCount)
    : bounded
  const modeLabel = view.mode === 'strict' ? 'Strict order' : view.mode === 'unordered' ? 'Any order' : 'Loose order'
  // Positions are saved positions, so their denominator is the saved total.
  // When nothing is omitted the saved and visible totals coincide and the
  // unbounded label keeps its established wording.
  const rangeLabel = neighborhood.bounded || neighborhood.savedTotal !== entries.length
    ? `Positions ${neighborhood.startPosition}–${neighborhood.endPosition} of ${neighborhood.savedTotal}`
    : `All ${neighborhood.total} positions shown`

  if (neighborhood.stops.length === 0) return null

  const windows = transitWindowOptions(entries)
  const customRange = !windows.some((option) => option.startIndex === bounded.startIndex)
  const trackRows = new Map(neighborhood.tracks.map((track, index) => [track.threadId, index * 2 + 2]))
  const prevIssueId = transitStepIssueId(entries, neighborhood.selectedIndex, -1)
  const nextIssueId = transitStepIssueId(entries, neighborhood.selectedIndex, 1)
  const prevPosition = entries[neighborhood.selectedIndex - 1]?.position
  const nextPosition = entries[neighborhood.selectedIndex + 1]?.position
  const previewNote = routeFull
    ? 'Full route: every saved position, in saved order.'
    : neighborhood.bounded
      ? 'Nearby saved stops only. Select any stop here or in the compact list to move this preview.'
      : 'Every saved stop fits in this preview.'

  return (
    <section
      aria-label={`Nearby stops for ${title}`}
      className="surface-panel min-w-0 rounded-2xl p-3 md:p-4"
      data-testid="reading-list-transit-map"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="text-[11px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
            Nearby stops
          </p>
          <h6 id={headingId} className="mt-1 break-words text-base font-black text-[var(--theme-text-primary)]">
            {title}
          </h6>
          <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
            {context ? `${context} · ` : ''}{modeLabel} · {neighborhood.total} included issue{neighborhood.total === 1 ? '' : 's'}
          </p>
        </div>
        <p className="shrink-0 text-xs font-bold text-[var(--theme-text-primary)]" data-testid="reading-list-transit-range">
          {rangeLabel}
        </p>
      </div>

      {bounded.bounded && (
        <div className="mt-3 flex flex-wrap items-center gap-2" data-testid="reading-list-transit-nav">
          <button
            type="button"
            data-reader-focus="prev"
            data-testid="reading-list-transit-prev"
            aria-disabled={prevIssueId == null}
            aria-label={
              prevIssueId == null
                ? 'Previous saved position, already at the first position'
                : `Previous saved position, go to position ${prevPosition}`
            }
            onClick={() => prevIssueId != null && onSelectIssue(prevIssueId)}
            className="min-h-11 rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-xs font-bold text-[var(--theme-text-muted)] transition-colors motion-reduce:transition-none hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] aria-disabled:opacity-50"
          >
            ‹ Prev
          </button>
          <button
            type="button"
            data-reader-focus="next"
            data-testid="reading-list-transit-next"
            aria-disabled={nextIssueId == null}
            aria-label={
              nextIssueId == null
                ? 'Next saved position, already at the last position'
                : `Next saved position, go to position ${nextPosition}`
            }
            onClick={() => nextIssueId != null && onSelectIssue(nextIssueId)}
            className="min-h-11 rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-xs font-bold text-[var(--theme-text-muted)] transition-colors motion-reduce:transition-none hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] aria-disabled:opacity-50"
          >
            Next ›
          </button>
          <select
            data-reader-focus="range-select"
            data-testid="reading-list-transit-range-select"
            aria-label="Jump to a position range"
            value={routeFull ? 'full' : bounded.startIndex}
            onChange={(event) => {
              const option = windows.find((item) => item.startIndex === Number(event.target.value))
              if (option) changeViewport({ anchor: option.issueId, full: false })
            }}
            className="min-h-11 min-w-0 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)] px-2 text-xs font-bold text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            {routeFull && <option value="full" disabled>Full route</option>}
            {!routeFull && customRange && (
              <option value={bounded.startIndex} disabled>Positions {bounded.startPosition}–{bounded.endPosition}</option>
            )}
            {windows.map((option) => (
              <option key={option.startIndex} value={option.startIndex}>
                Positions {option.startPosition}–{option.endPosition}
              </option>
            ))}
          </select>
          <button
            type="button"
            data-reader-focus="full-route"
            data-testid="reading-list-transit-full-route"
            aria-pressed={routeFull}
            onClick={() => changeViewport({ full: !routeFull, anchor })}
            className="min-h-11 rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-xs font-bold text-[var(--theme-text-muted)] transition-colors motion-reduce:transition-none hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            Full route
          </button>
        </div>
      )}

      <p className="mt-2 text-xs text-[var(--theme-text-muted)]">
        {previewNote}{' '}
        Tracks group issues by publishing series; the saved list order is the reading sequence, not an extra read-first requirement.
      </p>

      <div
        className={routeFull ? 'mt-3 flex flex-wrap gap-2' : 'mt-3 grid min-w-0 gap-1'}
        style={routeFull ? undefined : { gridTemplateColumns: `repeat(${neighborhood.windowSize}, minmax(0, 1fr))` }}
      >
        {neighborhood.tracks.map((track) => {
          const hue = transitTrackHue(track.threadId)
          const trackLabelId = `${headingId}-track-${track.threadId}`
          return (
            <div
              key={`track-${track.threadId}`}
              style={routeFull ? undefined : { gridColumn: '1 / -1', gridRow: (trackRows.get(track.threadId) ?? 2) - 1 }}
              className="min-w-0"
              data-testid="reading-list-transit-track"
              data-thread-id={track.threadId}
              data-track-hue={hue}
            >
              <p id={trackLabelId} className="mb-1 flex min-w-0 items-center gap-1.5 break-words text-xs font-semibold text-[var(--theme-text-primary)]">
                <span
                  aria-hidden="true"
                  className="h-2.5 w-2.5 shrink-0 rounded-full"
                  style={{ backgroundColor: `hsl(${hue} 62% 45%)` }}
                />
                {track.seriesName}
                <span className="sr-only"> publishing track, series {track.threadId}</span>
              </p>
            </div>
          )
        })}
        <ol className={routeFull ? 'grid w-full min-w-0 grid-cols-2 gap-2 sm:grid-cols-4' : 'contents'}>
          {neighborhood.stops.map(({ entry, entryIndex }) => {
            const hue = transitTrackHue(entry.thread_id)
            const selected = entry.issue_id === selectedIssueId
            const card = cardsByIssue.get(entry.issue_id)
            return (
              <li
                key={entry.issue_id}
                style={routeFull ? undefined : { gridRow: trackRows.get(entry.thread_id), gridColumn: entryIndex - neighborhood.startIndex + 1 }}
                className="min-w-0"
              >
                <button
                  type="button"
                  data-reader-focus={`stop-${entry.issue_id}`}
                  aria-pressed={selected}
                  aria-label={`Position ${entry.position}: ${entry.series_name} #${entry.issue_number}`}
                  onClick={() => onSelectIssue(entry.issue_id)}
                  className={`flex h-full min-h-11 w-full min-w-0 flex-col items-center gap-1 rounded-lg border p-1 text-center transition-colors motion-reduce:transition-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] sm:p-1.5 ${
                    selected
                      ? 'border-[var(--theme-continuity-accent)] bg-[var(--theme-bg-hover)]'
                      : 'border-[var(--theme-border)] bg-[var(--theme-bg-page)] hover:border-[var(--theme-continuity-accent)] hover:bg-[var(--theme-bg-hover)]'
                  }`}
                  data-testid="reading-list-transit-stop"
                >
                  <span
                    aria-hidden="true"
                    className={`flex h-5 min-w-5 items-center justify-center rounded-full px-1 text-[11px] font-black ${
                      selected
                        ? 'bg-[var(--theme-continuity-accent)] text-[var(--theme-bg-page)]'
                        : 'text-[var(--theme-text-primary)]'
                    }`}
                    style={selected ? undefined : { backgroundColor: `hsl(${hue} 62% 32%)` }}
                  >
                    {entry.position}
                  </span>
                  {card?.cover_image_url && (
                    <ImageWithLoading
                      // A stop renders at most 44x66; request the provider's
                      // compact variant rather than its full album art (#6722).
                      src={coverUrlForDisplay(card.cover_image_url, 'compact') ?? ''}
                      alt={`Transit stop cover for ${entry.series_name} #${entry.issue_number}`}
                      width={44}
                      height={66}
                      loading="lazy"
                      className="h-12 w-8 shrink-0 overflow-hidden rounded object-cover sm:h-[66px] sm:w-11"
                    />
                  )}
                  <span className="min-w-0 max-w-full break-words text-[11px] font-semibold leading-tight text-[var(--theme-text-primary)]">
                    {entry.series_name} #{entry.issue_number}
                  </span>
                </button>
              </li>
            )
          })}
        </ol>
      </div>
    </section>
  )
}
