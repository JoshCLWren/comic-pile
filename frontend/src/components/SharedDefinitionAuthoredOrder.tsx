import type { GlobalCblDefinitionDetail } from '../services/api-global-cbl'

/**
 * Authored entry order with checkpoint/gate markers and the caller's own mapping status.
 * An entry is "unmapped for you" when its position appears in the caller's unresolved references.
 */
export function SharedDefinitionAuthoredOrder({ definition }: { definition: GlobalCblDefinitionDetail }) {
  const unresolvedPositions = new Set(definition.my_unresolved_references.map((ref) => ref.position))
  if (definition.entries.length === 0) return null
  return (
    <ol className="space-y-1" data-testid="shared-definition-authored-order" aria-label="Authored order">
      {definition.entries.map((entry) => {
        const unresolved = unresolvedPositions.has(entry.position)
        return (
          <li key={entry.id} className="flex flex-wrap items-center gap-2 text-sm">
            <span className="w-8 text-xs text-[var(--theme-text-muted)]" aria-hidden="true">#{entry.position}</span>
            <span className={unresolved ? 'font-semibold text-[var(--theme-warning)]' : 'font-medium text-[var(--theme-text-primary)]'}>
              {unresolved ? 'Unmapped for you' : 'Mapped'}
            </span>
            {entry.is_checkpoint && (
              <span className="text-xs font-semibold text-[var(--theme-text-muted)]">· checkpoint</span>
            )}
            {entry.gate !== 'none' && (
              <span className="text-xs font-semibold text-[var(--theme-warning)]">· {entry.gate} gate</span>
            )}
          </li>
        )
      })}
    </ol>
  )
}
