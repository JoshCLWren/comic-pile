import { useId, useState } from 'react'
import { FunnelIcon, XMarkIcon } from '@heroicons/react/24/outline'
import { useDebounce } from '../../hooks/useDebounce'
import { useTags } from '../../hooks/useTags'
import type { Tag } from '../../services/api-tags'

/** Chips rendered at once; typing narrows the catalog instead of scrolling it. */
const MAX_VISIBLE_TAGS = 24

interface QueueTagFilterProps {
  /** Selected tag ids; several tags match any of them (library OR rule). */
  selectedTagIds: readonly number[]
  onSelectedTagIdsChange: (tagIds: number[]) => void
}

/**
 * My Comics tag filter (#8277): a labeled trigger in the Queue controls on
 * phone and desktop, selected tags as removable chips beside it, and an
 * inline panel to pick more. Selection is Queue browse state only; it never
 * reads or writes Roll's saved tag filters, and picking a tag assigns
 * nothing. The catalog loads only once the panel opens or a restored
 * selection needs its names.
 */
export function QueueTagFilter({ selectedTagIds, onSelectedTagIdsChange }: QueueTagFilterProps) {
  const [open, setOpen] = useState(false)
  const [search, setSearch] = useState('')
  const panelId = useId()
  const query = useDebounce(search.trim(), 250)
  const catalog = useTags(undefined, open || selectedTagIds.length > 0)
  const results = useTags(query, open && query !== '')

  const selected = new Set(selectedTagIds)
  const known = new Map<number, Tag>()
  for (const tag of [...(catalog.data?.tags ?? []), ...(results.data?.tags ?? [])]) {
    known.set(tag.id, tag)
  }
  const listed = (query !== '' ? results.data?.tags : catalog.data?.tags) ?? []
  // Private tags first so the reader's own tags (for example physical) are
  // never buried under the global catalog.
  const ordered = [
    ...listed.filter((tag) => tag.scope === 'private'),
    ...listed.filter((tag) => tag.scope !== 'private'),
  ]
  const shown = ordered.slice(0, MAX_VISIBLE_TAGS)
  const hiddenCount = ordered.length - shown.length
  const listLoading = query !== '' ? results.isLoading : catalog.isLoading
  const listError = query !== '' ? results.isError : catalog.isError

  const toggle = (tagId: number) => {
    onSelectedTagIdsChange(
      selected.has(tagId)
        ? selectedTagIds.filter((id) => id !== tagId)
        : [...selectedTagIds, tagId],
    )
  }

  return (
    <div className="flex min-w-0 flex-wrap items-center gap-1.5" data-testid="queue-tag-filter">
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={
          selectedTagIds.length > 0
            ? `Filter by tag, ${selectedTagIds.length} selected`
            : 'Filter by tag'
        }
        className="action-quiet inline-flex min-h-11 items-center gap-1.5 rounded-lg px-3 text-xs font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      >
        <FunnelIcon className="h-4 w-4" aria-hidden="true" />
        Tags
        {selectedTagIds.length > 0 && (
          <span
            aria-hidden="true"
            className="rounded-full bg-[var(--theme-primary-action)] px-1.5 text-[11px] font-bold text-[var(--theme-primary-action-text)]"
          >
            {selectedTagIds.length}
          </span>
        )}
      </button>
      {selectedTagIds.map((tagId) => {
        const tag = known.get(tagId)
        const name = tag?.name ?? `Tag ${tagId}`
        return (
          <span
            key={tagId}
            className="inline-flex min-h-11 items-center gap-1 rounded-full border border-[var(--theme-comic-accent)]/40 bg-[var(--theme-bg-panel)] py-1 pl-2.5 pr-1 text-xs font-semibold text-[var(--theme-text-primary)]"
          >
            {tag && (
              <span
                aria-hidden="true"
                className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
                style={{ backgroundColor: tag.color }}
              />
            )}
            <span className="max-w-32 truncate">{name}</span>
            <button
              type="button"
              onClick={() => toggle(tagId)}
              aria-label={`Remove tag filter ${name}`}
              className="flex h-8 w-8 items-center justify-center rounded-full text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              <XMarkIcon className="h-4 w-4" aria-hidden="true" />
            </button>
          </span>
        )
      })}
      {selectedTagIds.length > 0 && (
        <button
          type="button"
          onClick={() => onSelectedTagIdsChange([])}
          className="action-quiet min-h-11 rounded-lg px-2.5 text-xs font-semibold focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          Clear tag filter
        </button>
      )}
      {open && (
        <div
          id={panelId}
          className="w-full space-y-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3"
        >
          <p className="text-xs font-semibold text-[var(--theme-text-muted)]">
            Show series matching any selected tag
          </p>
          <input
            type="text"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            placeholder="Search your tags and global tags…"
            aria-label="Search tags"
            className="h-11 w-full rounded-lg px-3 text-sm form-control md:max-w-sm"
          />
          {listLoading ? (
            <p role="status" className="text-xs text-[var(--theme-text-muted)]">
              Loading tags…
            </p>
          ) : listError ? (
            <p role="alert" className="text-xs text-[var(--theme-text-muted)]">
              Tags could not load.{' '}
              <button
                type="button"
                onClick={() => void (query !== '' ? results.refetch() : catalog.refetch())}
                className="font-semibold underline decoration-dotted underline-offset-2"
              >
                Retry
              </button>
            </p>
          ) : shown.length === 0 ? (
            <p className="text-xs text-[var(--theme-text-muted)]">
              {query !== '' ? 'No matching tags.' : 'No tags yet.'}
            </p>
          ) : (
            <>
              <div className="flex flex-wrap gap-1.5" role="group" aria-label="Tags">
                {shown.map((tag) => {
                  const isSelected = selected.has(tag.id)
                  return (
                    <button
                      key={tag.id}
                      type="button"
                      onClick={() => toggle(tag.id)}
                      aria-pressed={isSelected}
                      aria-label={`Filter by tag ${tag.name}`}
                      className={`inline-flex min-h-11 items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
                        isSelected
                          ? 'border border-[var(--theme-comic-accent)]/40 bg-[var(--theme-bg-panel)] text-[var(--theme-comic-accent)]'
                          : 'action-quiet'
                      }`}
                    >
                      <span
                        aria-hidden="true"
                        className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
                        style={{ backgroundColor: tag.color }}
                      />
                      <span className="max-w-40 truncate">{tag.name}</span>
                      {tag.scope === 'global' && (
                        <span className="shrink-0 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">
                          Global
                        </span>
                      )}
                    </button>
                  )
                })}
              </div>
              {hiddenCount > 0 && (
                <p className="text-xs text-[var(--theme-text-muted)]">
                  …and {hiddenCount} more — keep typing to narrow the list.
                </p>
              )}
            </>
          )}
        </div>
      )}
    </div>
  )
}
