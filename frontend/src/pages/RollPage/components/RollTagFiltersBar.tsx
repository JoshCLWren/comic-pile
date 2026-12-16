import { useId, useRef, useState } from 'react'
import { FunnelIcon } from '@heroicons/react/24/outline'
import Modal from '../../../components/Modal'
import { useDebounce } from '../../../hooks/useDebounce'
import { useTags } from '../../../hooks/useTags'
import {
  draftFromSavedFilters,
  draftMatchesSaved,
  parseRollTagIncludeMode,
  useRollTagFilters,
  type RollTagFilterDraft,
} from '../../../hooks/useRollTagFilters'
import type { Tag } from '../../../services/api-tags'
import { isPhysicalTag } from '../rollReadingFormat'
import { activeFilterChips, RollActiveFilterChips } from './RollActiveFilterChips'
import { RollReadingFormatControl } from './RollReadingFormatControl'
import { RollTagFilterEditor } from './RollTagFilterEditor'

const PHYSICAL_SEARCH = 'physical'

/** Clear-saved-filters action shared by the filters panel and the filtered-out empty state. */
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
 * Roll filters (#6938): one Filters trigger opens a dialog with the reading
 * format and the tag filters, a bottom sheet below `md` and a centered panel
 * above it. With nothing saved only the trigger shows. Saved filters show as
 * removable chips beside it, so they stay evident without opening the panel.
 * The trigger and chips ride in the idle Roll toolbar (#6941), so this bar
 * carries no bottom margin of its own.
 *
 * Inside the panel the #6512 semantics hold: a format choice saves in one
 * click until the tag editor is open, and then it edits the draft. Edit opens
 * a draft that only Save writes, Reset returns it to the saved filters, and
 * Cancel (or closing the panel) discards it. Clear removes every saved filter
 * in one write.
 */
export function RollTagFiltersBar() {
  const { saved, isLoading, loadError, save, clear, isSaving, saveError } = useRollTagFilters()
  const [open, setOpen] = useState(false)
  const [draft, setDraft] = useState<RollTagFilterDraft | null>(null)
  const [search, setSearch] = useState('')
  const triggerRef = useRef<HTMLButtonElement>(null)
  const panelId = useId()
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
      <p role="alert" className="text-xs font-semibold text-[var(--theme-error)]">
        Roll tag filters could not load.
      </p>
    )
  }

  const active = saved?.active ?? false
  const chips = active && saved ? activeFilterChips(saved, physicalTag?.id) : []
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

  const write = (next: RollTagFilterDraft) => void save(next).catch(() => undefined)

  const applyFormat = (next: RollTagFilterDraft) => {
    if (draft !== null) {
      setDraft(next)
      return
    }
    write(next)
  }

  const closeEditor = () => {
    setDraft(null)
    setSearch('')
  }

  const closePanel = () => {
    closeEditor()
    setOpen(false)
  }

  const handleSave = async () => {
    if (!draft) return
    try {
      await save(draft)
      closeEditor()
    } catch {
      // saveError renders in the editor; the draft stays open for another attempt.
    }
  }

  return (
    <section aria-label="Roll tag filters" className="flex min-w-0 flex-wrap items-center gap-2" data-testid="roll-tag-filters">
      <button
        ref={triggerRef}
        type="button"
        onClick={() => setOpen(true)}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={chips.length > 0 ? `Filters, ${chips.length} active` : 'Filters'}
        className="action-quiet inline-flex min-h-11 items-center gap-2 rounded-xl px-3 text-sm font-semibold"
      >
        <FunnelIcon className="h-4 w-4" aria-hidden="true" />
        Filters
        {chips.length > 0 && (
          <span aria-hidden="true" className="rounded-full bg-[var(--theme-primary-action)] px-2 text-xs text-[var(--theme-primary-action-text)]">
            {chips.length}
          </span>
        )}
      </button>
      {saved && chips.length > 0 && (
        <RollActiveFilterChips saved={saved} chips={chips} disabled={isSaving} onRemove={write} />
      )}
      {!open && saveError && (
        <p role="alert" className="w-full text-xs font-semibold text-[var(--theme-error)]">
          Tag filters were not saved.
        </p>
      )}

      <Modal
        isOpen={open}
        title="Roll filters"
        onClose={closePanel}
        id={panelId}
        returnFocusRef={triggerRef}
        data-testid="roll-filters-panel"
      >
        <div className="space-y-4">
          {physicalTag && (
            <RollReadingFormatControl
              physicalId={physicalTag.id}
              filters={draft ?? draftFromSavedFilters(saved)}
              editorOpen={draft !== null}
              disabled={isSaving}
              onChange={applyFormat}
            />
          )}
          {draft === null ? (
            <div className="space-y-2">
              <p className="text-xs font-semibold text-[var(--theme-text-muted)]">Tags</p>
              {active && saved && (saved.include_tags.length > 0 || saved.exclude_tags.length > 0) ? (
                <ul className="flex flex-wrap items-center gap-1.5 text-xs" aria-label="Active Roll tag filters">
                  {saved.include_tags.length > 0 && (
                    <li className="text-[var(--theme-text-muted)]">{includeMode === 'all' ? 'All of' : 'Any of'}</li>
                  )}
                  {saved.include_tags.map((tag) => (
                    <li key={`include-${tag.id}`} className="font-semibold text-[var(--theme-text-primary)]">{tag.name}</li>
                  ))}
                  {saved.exclude_tags.length > 0 && <li className="text-[var(--theme-text-muted)]">Excluding</li>}
                  {saved.exclude_tags.map((tag) => (
                    <li key={`exclude-${tag.id}`} className="font-semibold text-[var(--theme-text-primary)] line-through">{tag.name}</li>
                  ))}
                </ul>
              ) : (
                <p className="text-xs text-[var(--theme-text-muted)]">No tag filters</p>
              )}
              {saveError && (
                <p role="alert" className="text-xs font-semibold text-[var(--theme-error)]">
                  Tag filters were not saved.
                </p>
              )}
              <div className="flex flex-wrap gap-2">
                <button
                  type="button"
                  onClick={() => setDraft(draftFromSavedFilters(saved))}
                  className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
                >
                  {active ? 'Edit tag filters' : 'Filter by tag'}
                </button>
                {active && (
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
          ) : (
            <RollTagFilterEditor
              draft={draft}
              onChange={setDraft}
              search={search}
              onSearch={setSearch}
              query={query}
              selected={selected}
              nameOf={nameOf}
              unselected={unselected}
              listLoading={listLoading}
              saveFailed={Boolean(saveError)}
              unchanged={unchanged}
              isSaving={isSaving}
              onReset={() => setDraft(draftFromSavedFilters(saved))}
              onCancel={closeEditor}
              onSave={() => void handleSave()}
            />
          )}
        </div>
      </Modal>
    </section>
  )
}
