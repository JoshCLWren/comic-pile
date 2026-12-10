import type { RollBootstrapResponse } from '../types/rollBootstrap'

/**
 * Read the server pending pointer from a retained Roll Bootstrap payload.
 *
 * Ambiguous-mutation recovery is the only reader: every UI consumer reads the
 * browser-owned pending selection instead (#6493/#6494), and #6497 replaces the
 * reconciliation path that still compares this server value. Confining the
 * field access to this adapter keeps the retired pointer out of hooks and
 * pages.
 *
 * @param bootstrap - Retained Roll Bootstrap payload, if any.
 * @returns Normalized pending thread id, or null when absent or malformed.
 */
export function bootstrapPendingThreadId(
  bootstrap: Pick<RollBootstrapResponse, 'pending_thread_id'> | null | undefined,
): number | null {
  const value = bootstrap?.pending_thread_id
  if (value === null || value === undefined) return null
  const normalized = Number(value)
  return Number.isFinite(normalized) ? normalized : null
}
