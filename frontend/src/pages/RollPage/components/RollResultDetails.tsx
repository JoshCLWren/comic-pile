import type { RollResultView } from '../../../types'

interface RollResultDetailsProps {
  /** The result view a successful offer seeded (#7511), or null. */
  view: RollResultView | null
  /** Why the roll picked this issue. */
  reason: string | null
  /** True while the issue's own metadata read has not answered. */
  showMetadata: boolean
  /** True while the issue's own tag read has not answered. */
  showTags: boolean
}

const TEXT_DIM = 'text-[11px] font-bold text-[var(--theme-text-dim)]'

/**
 * Result details from the offer response alone (#7511). The reason always
 * shows. Credits, the cover date and tags show only until the issue's own
 * reads answer, so the screen is complete while those reads are slow and the
 * richer view takes over when they land.
 */
export function RollResultDetails({ view, reason, showMetadata, showTags }: RollResultDetailsProps) {
  const credits = showMetadata ? view?.credits ?? [] : []
  const coverDate = showMetadata ? view?.cover_date ?? null : null
  const tags = showTags && view != null
    ? [...view.tags.characters, ...view.tags.teams, ...view.tags.other]
    : []
  if (reason == null && credits.length === 0 && coverDate == null && tags.length === 0) return null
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
