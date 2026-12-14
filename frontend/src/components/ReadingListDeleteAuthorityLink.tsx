import { Link } from 'react-router-dom'
import { messageFor } from './customCBLBuilderHelpers'

/** The Plan a blocked Reading List delete names as still claiming authority. */
function deleteAuthorityPlanId(message: string): number | null {
  const match = /authoritative for Reading Plan .*\(#(\d+)\)/.exec(message)
  return match ? Number(match[1]) : null
}

/**
 * The delete conflict names the Plan that still claims this list as its
 * authority. Turn that instruction into a reachable control instead of a
 * dead-end message (#6625).
 */
export function ReadingListDeleteAuthorityLink({ error }: { error: Error | null }) {
  const planId = error ? deleteAuthorityPlanId(messageFor(error, '')) : null
  if (planId == null) return null
  return (
    <p className="text-sm text-[var(--theme-text-muted)]">
      <Link
        className="font-bold text-[var(--theme-continuity-accent)] underline"
        to={`/continuity-plans/${planId}?relink=1`}
      >
        Open Reading Plan #{planId}
      </Link>{' '}
      to change its authoritative Reading List, then delete this list again.
    </p>
  )
}
