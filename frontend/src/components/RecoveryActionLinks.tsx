import { Link } from 'react-router-dom'
import type { ReadingBoundaryExplanation } from '../services/api-reading-boundaries'
import type { IssueCard } from '../services/issueCardsApi'
import { boundaryRecoveryLinks, type RecoveryLink } from '../utils/recoveryActions'

/** Render one existing-control deep link with the shared semantic vocabulary. */
export function RecoveryActionLink({ link }: { link: RecoveryLink }) {
  return (
    <Link
      to={link.to}
      data-testid={link.testId}
      data-recovery-kind={link.kind}
      className="inline-flex min-h-11 items-center font-medium text-[var(--theme-continuity-accent)] underline hover:text-[var(--theme-text-primary)]"
    >
      {link.label}
    </Link>
  )
}

/** Render all links relevant to a problem row, suitable for dense list rows. */
export function RecoveryActionLinks({ links }: { links: readonly RecoveryLink[] }) {
  if (links.length === 0) return null
  return (
    <ul className="mt-1 flex flex-wrap gap-x-3 gap-y-1" aria-label="Recovery actions">
      {links.map((item) => (
        <li key={item.kind} className="text-xs">
          <RecoveryActionLink link={item} />
        </li>
      ))}
    </ul>
  )
}

/**
 * Render the recovery links for one blocked row's canonical boundary (#6158).
 *
 * The Thread next-issue panel and the Queue row share this derivation so both
 * surfaces render the same named links and destinations as the Reading List
 * reader, with no dialog, control or provider call of their own.
 *
 * @param boundary - Canonical boundary projection for the row, if any.
 * @param cardsByIssue - The surface's batched issue cards indexed by id.
 */
export function BoundaryRecoveryLinks({
  boundary,
  cardsByIssue,
}: {
  boundary: ReadingBoundaryExplanation | null | undefined
  cardsByIssue: ReadonlyMap<number, IssueCard>
}) {
  return <RecoveryActionLinks links={boundaryRecoveryLinks(boundary, cardsByIssue)} />
}

export default RecoveryActionLinks
