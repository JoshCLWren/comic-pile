import { useState } from 'react'
import { FunnelIcon } from '@heroicons/react/24/outline'
import { useDebounce } from '../../../hooks/useDebounce'
import { useTags } from '../../../hooks/useTags'
import {
  draftFromSavedFilters,
  draftMatchesSaved,
  parseRollTagIncludeMode,
  useRollTagFilters,
  type RollTagFilterDraft,
} from '../../../hooks/useRollTagFilters'
import type { RollTagIncludeMode } from '../../../services/api-roll'
import type { Tag } from '../../../services/api-tags'
import { isPhysicalTag } from '../rollReadingFormat'
import { RollReadingFormatControl } from './RollReadingFormatControl'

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

const PHYSICAL_SEARCH = 'physical'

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

const chipClass =
  'inline-flex items-center rounded-full border border-[var(--theme-border)] px-2 py-0.5 text-xs font-semibold text-[var(--theme-text-primary)]'
const segmentClass = (active: boolean) =>
  `min-h-11 rounded-lg px-3 text-xs font-semibold border transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] ${
    active
      ? 'border-[var(--theme-primary-action)] bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)]'
      : 'border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)]'
  }`

/** Clear-saved-filters action shared by the bar and the filtered-out empty state. */
export function RollTagFiltersClearButton() {
  const { clear, isSaving } = useRollTagFilters()
  return (
    <button
      type="button"
      onClick={() => void clear().catch(() => undefined)}
      disabled={isSaving}
      className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
    >
      Clear tag filters
    </button>
  )
}

/**
 * Roll tag filter bar (#6512): the saved include tags with their explicit
 * ANY/ALL mode and the separate exclude tags stay visible; Edit opens a draft
 * that only Save writes. Reset returns the draft to the saved filters, Cancel
 * discards it, and Clear removes the saved filters in one write.
 */
export function RollTagFiltersBar() {
  const { saved, isLoading, loadError, save, clear, isSaving, saveError } = useRollTagFilters()
  const [draft, setDraft] = useState<RollTagFilterDraft | null>(null)
  const [search, setSearch] = useState('')
  const query = useDebounce(search.trim(), 250)
  const editing = draft !== null
  const catalog = useTags(undefined, editing)
  const results = useTags(query, editing && query !== '')
  // The reader's own `physical` tag: from the saved filters when it is there,
  // otherwise one bounded name search (#6776). It is never hardcoded.
  const savedTags = [...(saved?.include_tags ?? []), ...(saved?.exclude_tags ?? [])]
  const savedPhysical = savedTags.find(isPhysicalTag)
  const physicalLookup = useTags(PHYSICAL_SEARCH, !isLoading && !loadError && savedPhysical === undefined)
  const physicalTag = savedPhysical ?? physicalLookup.data?.tags?.find(isPhysicalTag)

  if (isLoading) return null
  if (loadError) {
    return (
      <p role="alert" className="mb-3 text-xs font-semibold text-[var(--theme-error)]">
        Roll tag filters could not load.
      </p>
    )
  }

  const active = saved?.active ?? false
  const includeMode = parseRollTagIncludeMode(saved?.include_mode ?? 'any')
  const unchanged = draft === null || draftMatchesSaved(draft, saved)

  const names = new Map<number, string>()
  for (const tag of [...(catalog.data?.tags ?? []), ...(results.data?.tags ?? []), ...savedTags]) {
    names.set(tag.id, tag.name)
  }
  const nameOf = (tagId: number) => names.get(tagId) ?? `Tag ${tagId}`
  const selectedIds = draft ? [...draft.includeTagIds, ...draft.excludeTagIds] : []
  const selected = [...selectedIds].sort((a, b) => nameOf(a).localeCompare(nameOf(b)))
  const listed: Tag[] = (query !== '' ? results.data?.tags : catalog.data?.tags) ?? []
  const unselected = listed.filter((tag) => !selectedIds.includes(tag.id))
  const listLoading = query !== '' ? results.isLoading : catalog.isLoading

  const applyFormat = (next: RollTagFilterDraft) => {
    if (draft !== null) {
      setDraft(next)
      return
    }
    void save(next).catch(() => undefined)
  }

  const closeEditor = () => {
    setDraft(null)
    setSearch('')
  }

  const handleSave = async () => {
    if (!draft) return
    try {
      await save(draft)
      closeEditor()
    } catch {
      // saveError renders below; the draft stays open for another attempt.
    }
  }

  return (
    <section aria-label="Roll tag filters" className="mb-3 shrink-0 space-y-2" data-testid="roll-tag-filters">
      <div className="flex flex-wrap items-center gap-2">
        <FunnelIcon className="h-4 w-4 text-[var(--theme-text-muted)]" aria-hidden="true" />
        {active && saved ? (
          <ul className="flex flex-wrap items-center gap-1.5" aria-label="Active Roll tag filters">
            {saved.include_tags.length > 0 && (
              <li className="text-xs text-[var(--theme-text-muted)]">
                {includeMode === 'all' ? 'All of' : 'Any of'}
              </li>
            )}
            {saved.include_tags.map((tag) => (
              <li key={`include-${tag.id}`} className={chipClass}>{tag.name}</li>
            ))}
            {saved.exclude_tags.length > 0 && (
              <li className="text-xs text-[var(--theme-text-muted)]">Excluding</li>
            )}
            {saved.exclude_tags.map((tag) => (
              <li key={`exclude-${tag.id}`} className={`${chipClass} line-through`}>{tag.name}</li>
            ))}
          </ul>
        ) : (
          <p className="text-xs text-[var(--theme-text-muted)]">No tag filters</p>
        )}
        <div className="ml-auto flex gap-2">
          {draft === null && (
            <button
              type="button"
              onClick={() => setDraft(draftFromSavedFilters(saved))}
              className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
            >
              {active ? 'Edit tag filters' : 'Filter by tag'}
            </button>
          )}
          {active && draft === null && (
            <button
              type="button"
              onClick={() => void clear().catch(() => undefined)}
              disabled={isSaving}
              className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
            >
              Clear tag filters
            </button>
          )}
        </div>
      </div>

      {physicalTag && (
        <RollReadingFormatControl
          physicalId={physicalTag.id}
          filters={draft ?? draftFromSavedFilters(saved)}
          editorOpen={draft !== null}
          disabled={isSaving}
          onChange={applyFormat}
        />
      )}
      {draft === null && saveError && (
        <p role="alert" className="text-xs font-semibold text-[var(--theme-error)]">
          Tag filters were not saved.
        </p>
      )}

      {draft !== null && (
        <div className="surface-panel space-y-3 rounded-xl border border-[var(--theme-border)] p-3" data-testid="roll-tag-filters-editor">
          <fieldset className="flex flex-wrap items-center gap-2">
            <legend className="mb-1 text-xs font-semibold text-[var(--theme-text-muted)]">Include tags</legend>
            {(['any', 'all'] as const).map((mode) => (
              <button
                key={mode}
                type="button"
                aria-pressed={draft.includeMode === mode}
                onClick={() => setDraft({ ...draft, includeMode: mode })}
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
              onChange={(event) => setSearch(event.target.value)}
              placeholder="Find a tag, like physical"
              className="mt-1 block min-h-11 w-full rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-base text-[var(--theme-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] md:text-sm"
            />
          </label>
          {selected.length > 0 && (
            <ul className="space-y-2" aria-label="Selected tags">
              {selected.map((tagId) => (
                <TagRoleRow key={tagId} tagId={tagId} name={nameOf(tagId)} draft={draft} onChange={setDraft} />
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
                <TagRoleRow key={tag.id} tagId={tag.id} name={tag.name} draft={draft} onChange={setDraft} />
              ))}
            </ul>
          )}
          {saveError && (
            <p role="alert" className="text-xs font-semibold text-[var(--theme-error)]">
              Tag filters were not saved. Your draft is still here.
            </p>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <button
              type="button"
              onClick={() => setDraft(draftFromSavedFilters(saved))}
              disabled={unchanged || isSaving}
              className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
            >
              Reset
            </button>
            <button
              type="button"
              onClick={closeEditor}
              disabled={isSaving}
              className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => void handleSave()}
              disabled={unchanged || isSaving}
              className="min-h-11 rounded-xl bg-[var(--theme-primary-action)] px-4 text-sm font-semibold text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-50"
            >
              Save tag filters
            </button>
          </div>
        </div>
      )}
    </section>
  )
}
