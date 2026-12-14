import type { DieStateResponse } from '../../services/rollResourcesApi'

/**
 * Selected die for #4352, derived during render (no effect/no state):
 * scoped die-state only, defaulting to d6 until the die has been read. A
 * failed refetch keeps the last committed die (writes seed it), so the d6
 * default never masquerades as a committed die after a write (#6029).
 */
export function resolveRollSelectedDie(
  scopedDieState: DieStateResponse | null | undefined,
): number {
  return scopedDieState?.die ?? 6
}
