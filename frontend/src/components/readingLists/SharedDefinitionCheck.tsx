import { action, type useSharedListLookup } from './sharedDefinitionQueries'

/**
 * Reader-initiated shared-definition lookup for one open Reading List.
 *
 * An owned list only joins a shared definition when the reader asks for that
 * view (or already loaded the catalog this session), so a cold editor load
 * issues no catalog request (#4503 route request budgets). The states are
 * explicit: checking, no match inside the scanned window, or nothing left to
 * say because the shared editor already replaced this affordance.
 */
export function SharedDefinitionCheck({ lookup, disabled }: {
  lookup: ReturnType<typeof useSharedListLookup>
  disabled: boolean
}) {
  const { shared, requested, request } = lookup
  if (shared.summary) return null
  if (shared.pending) {
    return <p role="status" className="text-sm text-[var(--theme-text-muted)]">Checking for a shared definition…</p>
  }
  if (!requested) {
    return <button className={action} type="button" onClick={request} disabled={disabled}>Check for a shared definition</button>
  }
  if (shared.exhausted) {
    return <p className="text-xs text-[var(--theme-text-muted)]">No shared definition matched this list in the most recently loaded shared lists.</p>
  }
  return null
}