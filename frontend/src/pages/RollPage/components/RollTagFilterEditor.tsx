import type { RollTagFilterDraft } from '../../../hooks/useRollTagFilters'
import type { RollTagIncludeMode } from '../../../services/api-roll'
import type { Tag } from '../../../services/api-tags'

type TagRole = 'off' | 'include' | 'exclude'

const ROLE_LABELS: Record<TagRole, string> = { off: 'Off', include: 'Include', exclude: 'Exclude' }
const MODE_LABELS: Record<RollTagIncludeMode, string> = { any: 'Match any', all: 'Match all' }

function roleOf(draft: RollTagFilterDraft, tagId: number): TagRole {
  if (draft.excludeTagIds.includes(tagId)) return 'exclude'
  return draft.includeTagIds.includes(tagId) ? 'include' : 'off'
}

function withRole(draft: RollTagFilterDraft, tagId: number, role: TagRole): RollTagFilterDraft {
  const includeTagIds = draft.includeTagIds.filter((id) => id !== tagId)
  const excludeTagIds = draft.excludeTagIds.filter((id) => id !== tagId)
  if (role === 'include') includeTagIds.push(tagId)
  if (role === 'exclude') excludeTagIds.push(tagId)
  return { ...draft, includeTagIds, excludeTagIds }
}

export const segmentClass = (active: boolean) =>
  `min-h-11 rounded-lg px-3 text-xs font-semibold border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] ${
    active
      ? 'border-[var(--theme-primary-action)] bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)]'
      : 'border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)]'
  }`

function TagRoleRow({ tagId, name, draft, onChange }: {
  tagId: number
  name: string
  draft: RollTagFilterDraft
  onChange: (next: RollTagFilterDraft) => void
}) {
  const role = roleOf(draft, tagId)
  return (
    <li className="flex flex-wrap items-center gap-2">
      <span className="min-w-0 flex-1 truncate text-sm text-[var(--theme-text-primary)]">{name}</span>
      <div role="group" aria-label={`${name} filter`} className="flex gap-1">
        {(['off', 'include', 'exclude'] as const).map((option) => (
          <button
            key={option}
            type="button"
            aria-pressed={role === option}
            onClick={() => onChange(withRole(draft, tagId, option))}
            className={segmentClass(role === option)}
          >
            {ROLE_LABELS[option]}
          </button>
        ))}
      </div>
    </li>
  )
}

interface Props {
  draft: RollTagFilterDraft
  onChange: (next: RollTagFilterDraft) => void
  search: string
  onSearch: (value: string) => void
  /** The debounced search term the lists below reflect. */
  query: string
  selected: number[]
  nameOf: (tagId: number) => string
  unselected: Tag[]
  listLoading: boolean
  saveFailed: boolean
  unchanged: boolean
  isSaving: boolean
  onReset: () => void
  onCancel: () => void
  onSave: () => void
}

/**
 * The tag filter draft editor (#6512): include tags with their ANY/ALL mode
 * and exclude tags. Only Save writes; Reset returns to the saved filters and
 * Cancel discards the draft.
 */
export function RollTagFilterEditor({
  draft,
  onChange,
  search,
  onSearch,
  query,
  selected,
  nameOf,
  unselected,
  listLoading,
  saveFailed,
  unchanged,
  isSaving,
  onReset,
  onCancel,
  onSave,
}: Props) {
  return (
    <div className="space-y-3" data-testid="roll-tag-filters-editor">
      <fieldset className="flex flex-wrap items-center gap-2">
        <legend className="mb-1 text-xs font-semibold text-[var(--theme-text-muted)]">Include tags</legend>
        {(['any', 'all'] as const).map((mode) => (
          <button
            key={mode}
            type="button"
            aria-pressed={draft.includeMode === mode}
            onClick={() => onChange({ ...draft, includeMode: mode })}
            className={segmentClass(draft.includeMode === mode)}
          >
            {MODE_LABELS[mode]}
          </button>
        ))}
      </fieldset>
      <label className="block text-xs font-semibold text-[var(--theme-text-muted)]">
        Search tags
        <input
          type="search"
          value={search}
          onChange={(event) => onSearch(event.target.value)}
          placeholder="Find a tag, like physical"
          className="mt-1 block min-h-11 w-full rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-base text-[var(--theme-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] md:text-sm"
        />
      </label>
      {selected.length > 0 && (
        <ul className="space-y-2" aria-label="Selected tags">
          {selected.map((tagId) => (
            <TagRoleRow key={tagId} tagId={tagId} name={nameOf(tagId)} draft={draft} onChange={onChange} />
          ))}
        </ul>
      )}
      {listLoading ? (
        <p className="text-xs text-[var(--theme-text-muted)]">Loading tags…</p>
      ) : unselected.length === 0 ? (
        <p className="text-xs text-[var(--theme-text-muted)]">
          {query !== '' ? `No other tags match "${query}".` : selected.length > 0 ? 'No other tags.' : 'You have no tags yet.'}
        </p>
      ) : (
        <ul className="max-h-64 space-y-2 overflow-y-auto" aria-label="Tags">
          {unselected.map((tag) => (
            <TagRoleRow key={tag.id} tagId={tag.id} name={tag.name} draft={draft} onChange={onChange} />
          ))}
        </ul>
      )}
      {saveFailed && (
        <p role="alert" className="text-xs font-semibold text-[var(--theme-error)]">
          Tag filters were not saved. Your draft is still here.
        </p>
      )}
      <div className="flex flex-wrap justify-end gap-2">
        <button
          type="button"
          onClick={onReset}
          disabled={unchanged || isSaving}
          className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
        >
          Reset
        </button>
        <button
          type="button"
          onClick={onCancel}
          disabled={isSaving}
          className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={onSave}
          disabled={unchanged || isSaving}
          className="min-h-11 rounded-xl bg-[var(--theme-primary-action)] px-4 text-sm font-semibold text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-50"
        >
          Save tag filters
        </button>
      </div>
    </div>
  )
}
