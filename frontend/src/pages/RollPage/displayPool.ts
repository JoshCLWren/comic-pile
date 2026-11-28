import type { RollBootstrapThread } from '../../types/rollBootstrap'

/** An explicitly empty scoped result means zero eligible faces, not a bootstrap fallback. */
export function resolveDisplayedPool(pool: RollBootstrapThread[], eligibleThreadIds?: number[] | null): RollBootstrapThread[] {
  if (eligibleThreadIds == null) return pool
  // A repeated id must still produce exactly one face. Dedupe the ordered
  // scoped ids before projection so face order stays authoritative and no
  // series can be shown twice.
  const byId = new Map(pool.map((thread) => [thread.id, thread]))
  return [...new Set(eligibleThreadIds)].flatMap((id) => {
    const thread = byId.get(id)
    return thread == null ? [] : [thread]
  })
}
