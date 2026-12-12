import ImageWithLoading from '../ImageWithLoading'
import type { IssueCard } from '../../services/issueCardsApi'
import { coverUrlForDisplay } from '../../utils/coverImageSource'

interface ReadingListCoverStripProps {
  /** Canonical issue ids in authored order. */
  issueIds: readonly number[]
  /** One bounded issue-card batch indexed by canonical id, never one fetch per cover. */
  cardsByIssue: ReadonlyMap<number, IssueCard>
  /** Accessible label for the strip. */
  label: string
  /** Maximum covers shown; the strip is presentation only and never changes the list. */
  max?: number
  /** Override the image alt prefix when the same issue is shown in multiple regions. */
  altPrefix?: string
}

/**
 * A compact strip of real provider cover URLs from the shared issue-card read
 * model. Missing or failed covers are omitted instead of being replaced with
 * placeholder art.
 */
export function ReadingListCoverStrip({
  issueIds,
  cardsByIssue,
  label,
  max = 5,
  altPrefix = 'Cover for',
}: ReadingListCoverStripProps) {
  const covers = issueIds
    .slice(0, max)
    .map((issueId) => cardsByIssue.get(issueId))
    .filter((card): card is IssueCard => Boolean(card?.cover_image_url))

  if (covers.length === 0) return null

  return (
    <ul aria-label={label} className="flex flex-wrap items-end gap-1.5" data-testid="reading-list-cover-strip">
      {covers.map((card) => (
        <li key={card.issue_id} className="overflow-hidden rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-page)]">
          <ImageWithLoading
            src={coverUrlForDisplay(card.cover_image_url, 'compact') ?? ''}
            alt={`${altPrefix} ${card.thread_title} #${card.issue_number}`}
            width={44}
            height={66}
            loading="lazy"
            className="h-[66px] w-11 object-cover"
          />
        </li>
      ))}
    </ul>
  )
}
