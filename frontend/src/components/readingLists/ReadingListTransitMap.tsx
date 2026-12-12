import { useId } from 'react'
import ImageWithLoading from '../ImageWithLoading'
import type { IssueCard } from '../../services/issueCardsApi'
import type { ReadingListReader as ReadingListView } from '../../services/api-custom-cbl'
import { buildTransitNeighborhood } from '../../utils/readingListTransit'

interface ReadingListTransitMapProps {
  view: ReadingListView
  cardsByIssue: ReadonlyMap<number, IssueCard>
  selectedIssueId: number | null
  onSelectIssue: (issueId: number) => void
}

/**
 * One bounded neighborhood of the saved reading sequence.
 *
 * The map is a presentation of the exact reader entries: it never shortens the
 * compact list, fetches no extra cards, and never invents a prerequisite. A
 * publishing-thread track groups stops by stable ComicPile thread id, while the
 * authored positions keep the saved reading order visible left to right.
 */
export function ReadingListTransitMap({
  view,
  cardsByIssue,
  selectedIssueId,
  onSelectIssue,
}: ReadingListTransitMapProps) {
  const headingId = useId()
  const entries = view.entries ?? []
  const neighborhood = buildTransitNeighborhood(entries, selectedIssueId)
  const modeLabel = view.mode === 'strict' ? 'Strict order' : 'Loose order'
  const rangeLabel = neighborhood.bounded
    ? `Positions ${neighborhood.startPosition}–${neighborhood.endPosition} of ${neighborhood.total}`
    : `All ${neighborhood.total} positions shown`

  if (neighborhood.stops.length === 0) return null

  return (
    <section
      aria-label={`Nearby stops for ${view.name}`}
      className="surface-panel min-w-0 rounded-2xl p-3 md:p-4"
      data-testid="reading-list-transit-map"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="text-[11px] font-black uppercase tracking-wider text-[var(--theme-continuity-accent)]">
            Nearby stops
          </p>
          <h6 id={headingId} className="mt-1 break-words text-base font-black text-[var(--theme-text-primary)]">
            {view.name}
          </h6>
          <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
            {modeLabel} · {neighborhood.total} included issue{neighborhood.total === 1 ? '' : 's'}
          </p>
        </div>
        <p className="shrink-0 text-xs font-bold text-[var(--theme-text-primary)]" data-testid="reading-list-transit-range">
          {rangeLabel}
        </p>
      </div>

      <p className="mt-2 text-xs text-[var(--theme-text-muted)]">
        {neighborhood.bounded
          ? 'Nearby saved stops only. Select any stop here or in the compact list to move this preview.'
          : 'Every saved stop fits in this preview.'}{' '}
        Tracks group issues by publishing series; the saved list order is the reading sequence, not an extra prerequisite.
      </p>

      <div className="mt-3 space-y-3">
        {neighborhood.tracks.map((track) => {
          const trackLabelId = `${headingId}-track-${track.threadId}`
          return (
            <div
              key={`track-${track.threadId}`}
              role="group"
              aria-labelledby={trackLabelId}
              className="min-w-0"
              data-testid="reading-list-transit-track"
              data-thread-id={track.threadId}
            >
              <p id={trackLabelId} className="mb-1 break-words text-xs font-semibold text-[var(--theme-text-primary)]">
                {track.seriesName}
                <span className="sr-only"> publishing track, thread {track.threadId}</span>
              </p>
              <ol
                className="grid min-w-0 gap-1"
                style={{ gridTemplateColumns: `repeat(${neighborhood.windowSize}, minmax(0, 1fr))` }}
              >
                {track.stops.map(({ entry, entryIndex }) => {
                  const selected = entry.issue_id === selectedIssueId
                  const card = cardsByIssue.get(entry.issue_id)
                  return (
                    <li
                      key={`${track.threadId}-${entry.issue_id}`}
                      style={{ gridColumn: `${entryIndex - neighborhood.startIndex + 1}` }}
                      className="min-w-0"
                    >
                      <button
                        type="button"
                        aria-pressed={selected}
                        aria-label={`Position ${entry.position}: ${entry.series_name} #${entry.issue_number}`}
                        onClick={() => onSelectIssue(entry.issue_id)}
                        className={`flex h-full min-h-11 w-full min-w-0 flex-col items-center gap-1 rounded-lg border p-1 text-center transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] sm:p-1.5 ${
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
                              : 'bg-[var(--theme-bg-hover)] text-[var(--theme-text-primary)]'
                          }`}
                        >
                          {entry.position}
                        </span>
                        {card?.cover_image_url && (
                          <ImageWithLoading
                            src={card.cover_image_url}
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
          )
        })}
      </div>
    </section>
  )
}
