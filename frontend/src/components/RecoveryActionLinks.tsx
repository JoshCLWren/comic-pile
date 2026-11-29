import { Link } from 'react-router-dom'
import type { RecoveryLink } from '../utils/recoveryActions'

/** Render one existing-control deep link with the shared semantic vocabulary. */
export function RecoveryActionLink({ link }: { link: RecoveryLink }) {
  return (
    <Link
      to={link.to}
      data-testid={link.testId}
      data-recovery-kind={link.kind}
      className="inline-flex min-h-11 items-center text-[var(--theme-continuity-accent)] underline hover:text-[var(--theme-text-primary)]"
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

export default RecoveryActionLinks
