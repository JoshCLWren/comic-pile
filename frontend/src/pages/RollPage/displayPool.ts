import type { RollBootstrapThread } from '../../types/rollBootstrap'

/** An explicitly empty scoped result means zero eligible faces, not a bootstrap fallback. */
export function resolveDisplayedPool(pool: RollBootstrapThread[], eligibleThreadIds?: number[] | null): RollBootstrapThread[] {
  if (eligibleThreadIds == null) return pool
  const byId = new Map(pool.map((thread) => [thread.id, thread]))
  return eligibleThreadIds.flatMap((id) => {
    const thread = byId.get(id)
    return thread == null ? [] : [thread]
  })
}
