import type { RollResultView } from '../../../types'

interface RollResultDetailsProps {
  /** The result view a successful offer seeded (#7511), or null. */
  view: RollResultView | null
  /** Why the roll picked this issue. */
  reason: string | null
  /** True while the issue's own metadata has not answered with data to show. */
  showMetadata: boolean
  /** True while the issue's own tags have not answered with data to show. */
  showTags: boolean
  /** True while the issue's own metadata read is still pending. */
  metadataPending: boolean
  /** True while the issue's own tag read is still pending. */
  tagsPending: boolean
}

const TEXT_DIM = 'text-[11px] font-bold text-[var(--theme-text-dim)]'

/**
 * Result details from the offer response alone (#7511). The reason always
 * shows. Credits, the cover date and tags show only until the issue's own
 * reads answer, so the screen is complete while those reads are slow and the
 * richer view takes over when they land.
 */
export function RollResultDetails({ view, reason, showMetadata, showTags, metadataPending, tagsPending }: RollResultDetailsProps) {
  const credits = showMetadata ? view?.credits ?? [] : []
  const coverDate = showMetadata ? view?.cover_date ?? null : null
  const tags = showTags && view != null
    ? [...view.tags.characters, ...view.tags.teams, ...view.tags.other]
    : []
  if (reason == null && credits.length === 0 && coverDate == null && tags.length === 0) {
    // #7545: while the issue's own reads are still in flight, reserve the
    // credits and tag slots at their loaded heights (11px text lines and
    // one chip row) instead of rendering nothing and popping in later.
    // A settled empty result renders nothing, as before. A failed or unmapped
    // read is not pending, so it must not keep the skeleton up forever.
    if (!metadataPending && !tagsPending) return null
    return (
      <div data-testid="roll-result-details-skeleton" role="status" aria-live="polite" className="min-w-0">
        <span className="sr-only">Loading comic details…</span>
        {metadataPending && (
          <div aria-hidden="true" className="space-y-1">
            <span className="block h-4 w-32 max-w-full rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
            <span className="block h-4 w-52 max-w-full rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
          </div>
        )}
        {tagsPending && (
          <div aria-hidden="true" className={`flex flex-wrap gap-1.5 ${metadataPending ? 'mt-2' : ''}`}>
            <span className="block h-[22px] w-20 max-w-full rounded-full bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
            <span className="block h-[22px] w-16 max-w-full rounded-full bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
          </div>
        )}
      </div>
    )
  }
  return (
    <div className="min-w-0 space-y-2">
      {reason ? (
        <p data-testid="roll-result-reason" className="text-sm leading-snug text-[var(--theme-text-primary)] break-words">
          {reason}
        </p>
      ) : null}
      {credits.length > 0 || coverDate != null ? (
        <div data-testid="roll-result-credits" className={`${TEXT_DIM} space-y-1`}>
          {coverDate ? <p>Cover date: {coverDate}</p> : null}
          {credits.length > 0 ? (
            <ul className="flex flex-wrap gap-x-3 gap-y-1">
              {credits.map((credit) => (
                <li key={`${credit.role}:${credit.name}`}>
                  {credit.name} <span className="text-[var(--theme-text-muted)]">({credit.role})</span>
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}
      {tags.length > 0 ? (
        <ul data-testid="roll-result-tags" aria-label="Tags" className="flex flex-wrap gap-1.5">
          {tags.map((tag) => (
            <li
              key={tag}
              className="rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-xs font-bold text-[var(--theme-text-muted)]"
            >
              {tag}
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  )
}
