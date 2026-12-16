import { XMarkIcon } from '@heroicons/react/24/outline'
import { draftFromSavedFilters, parseRollTagIncludeMode, type RollTagFilterDraft } from '../../../hooks/useRollTagFilters'
import type { RollTagFiltersResponse } from '../../../services/api-roll'
import { formatOf, withFormat } from '../rollReadingFormat'

interface Chip {
  key: string
  label: string
  kind: 'format' | 'include' | 'exclude'
  next: RollTagFilterDraft
}

/**
 * The saved Roll filters as removable chips (#6938). A Physical or Digital
 * reading format shows as one format chip, and the physical tag behind it is
 * not repeated as a tag chip. Every other include and exclude tag gets its
 * own chip, and removing one writes the saved filters without it.
 */
export function activeFilterChips(saved: RollTagFiltersResponse, physicalId: number | undefined): Chip[] {
  const base = draftFromSavedFilters(saved)
  const format = physicalId === undefined ? 'all' : formatOf(base, physicalId)
  const chips: Chip[] = []
  if (physicalId !== undefined && (format === 'physical' || format === 'digital')) {
    const change = withFormat(base, physicalId, 'all')
    chips.push({
      key: 'format',
      label: format === 'physical' ? 'Physical only' : 'Digital only',
      kind: 'format',
      next: change.draft,
    })
  }
  const hidden = format === 'physical' || format === 'digital' ? physicalId : undefined
  for (const tag of saved.include_tags) {
    if (tag.id === hidden) continue
    chips.push({
      key: `include-${tag.id}`,
      label: tag.name,
      kind: 'include',
      next: { ...base, includeTagIds: base.includeTagIds.filter((id) => id !== tag.id) },
    })
  }
  for (const tag of saved.exclude_tags) {
    if (tag.id === hidden) continue
    chips.push({
      key: `exclude-${tag.id}`,
      label: tag.name,
      kind: 'exclude',
      next: { ...base, excludeTagIds: base.excludeTagIds.filter((id) => id !== tag.id) },
    })
  }
  return chips
}

const chipClass =
  'inline-flex min-h-11 items-center gap-1 rounded-full border border-[var(--theme-border)] pl-3 pr-1 text-xs font-semibold text-[var(--theme-text-primary)]'

const KIND_PREFIX: Record<Chip['kind'], string> = { format: 'Format', include: 'Include', exclude: 'Exclude' }

export function RollActiveFilterChips({ saved, chips, disabled, onRemove, ariaLabel = 'Active Roll filters' }: {
  ariaLabel?: string
  saved: RollTagFiltersResponse
  chips: Chip[]
  disabled: boolean
  onRemove: (next: RollTagFilterDraft) => void
}) {
  const includeMode = parseRollTagIncludeMode(saved.include_mode)
  const includes = chips.filter((chip) => chip.kind === 'include')
  return (
    <ul className="flex min-w-0 flex-wrap items-center gap-1.5" aria-label={ariaLabel}>
      {chips.map((chip, index) => (
        <li key={chip.key} className="contents">
          {chip.kind === 'include' && chip === includes[0] && includes.length > 1 && (
            <span className="text-xs text-[var(--theme-text-muted)]">{includeMode === 'all' ? 'All of' : 'Any of'}</span>
          )}
          {chip.kind === 'exclude' && chips[index - 1]?.kind !== 'exclude' && (
            <span className="text-xs text-[var(--theme-text-muted)]">Excluding</span>
          )}
          <span className={`${chipClass} ${chip.kind === 'exclude' ? 'line-through' : ''}`}>
            <span className="sr-only">{KIND_PREFIX[chip.kind]}: </span>
            {chip.label}
            <button
              type="button"
              disabled={disabled}
              onClick={() => onRemove(chip.next)}
              aria-label={`Remove ${chip.label} filter`}
              className="inline-flex h-11 w-11 items-center justify-center rounded-full text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50"
            >
              <XMarkIcon className="h-4 w-4" aria-hidden="true" />
            </button>
          </span>
        </li>
      ))}
    </ul>
  )
}
