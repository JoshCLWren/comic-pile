import { useEffect, useId, useRef, useState } from 'react'
import { XMarkIcon } from '@heroicons/react/24/outline'
import Modal from '../../components/Modal'
import { useTags } from '../../hooks/useTags'
import type { Tag } from '../../services/api-tags'
import {
  MAX_QUEUE_TAG_FILTERS,
  QUEUE_TAG_LIMIT_MESSAGE,
} from './useQueueBrowseState'

const TAG_SEARCH_DEBOUNCE_MS = 250

interface QueueTagFilterControlProps {
  /** Selected effective-tag ids, in any order (#8277). */
  tagIds: readonly number[]
  /** Reader-facing bound message when an add was refused at the server cap. */
  tagLimitMessage?: string | null
  onToggleTag: (tagId: number) => void
  onClearTags: () => void
}

/**
 * Effective-tag filter for the My Comics queue (#8277).
 *
 * One `Tags` trigger rides in the queue control row on every viewport, so the
 * filter is discoverable on a phone without hunting inside the separate
 * library discovery panel. The dialog lists the reader's visible tags (own
 * private tags and global tags, from the existing tag catalog) and applies
 * each toggle immediately: queue browsing is retained browse state, never a
 * saved Roll filter, and it never assigns tags or changes eligibility.
 *
 * Selected tags are OR-ed for inclusion, the same library tag behavior the
 * discovery panel uses; the rule is stated in the panel so the match is never
 * a surprise.
 */
export function QueueTagFilterControl({
  tagIds,
  tagLimitMessage,
  onToggleTag,
  onClearTags,
}: QueueTagFilterControlProps) {
  const [open, setOpen] = useState(false)
  const [search, setSearch] = useState('')
  const [query, setQuery] = useState('')
  const triggerRef = useRef<HTMLButtonElement>(null)
  const panelId = useId()
  // The tag search debounces through a ref timer, the same pattern the queue
  // search input uses: a closed panel never holds a pending timer.
  const searchDebounceRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  useEffect(() => {
    return () => {
      if (searchDebounceRef.current) clearTimeout(searchDebounceRef.current)
    }
  }, [])

  const handleSearchChange = (value: string) => {
    setSearch(value)
    if (searchDebounceRef.current) clearTimeout(searchDebounceRef.current)
    searchDebounceRef.current = setTimeout(() => {
      searchDebounceRef.current = null
      setQuery(value.trim())
    }, TAG_SEARCH_DEBOUNCE_MS)
  }

  // The catalog read waits for the reader to open the panel (#4501 pattern),
  // or for an active selection that needs names for its chips; typing narrows
  // the list through the same canonical tag list key.
  const catalog = useTags(undefined, open || tagIds.length > 0)
  const results = useTags(query, open && query !== '')

  const activeCount = tagIds.length
  // Unselected options are disabled at the server's 20-id bound; selected
  // chips stay removable so the reader can always make room.
  const atTagLimit = activeCount >= MAX_QUEUE_TAG_FILTERS
  // Surface the bound whenever the cap is reached, not only after a refused
  // toggle: unselected options are disabled here, so a click cannot report it.
  const limitNotice = tagLimitMessage ?? (atTagLimit ? QUEUE_TAG_LIMIT_MESSAGE : null)
  const selectedIds = [...tagIds]
  const listed: Tag[] = (query !== '' ? results.data?.tags : catalog.data?.tags) ?? []
  // Resolve names for the selected chips even when the current list is a
  // narrowed search result or the catalog is still loading.
  const names = new Map<number, { name: string; color: string | null }>()
  for (const tag of [...(catalog.data?.tags ?? []), ...(results.data?.tags ?? [])]) {
    names.set(tag.id, { name: tag.name, color: tag.color })
  }
  const listLoading = query !== '' ? results.isLoading : catalog.isLoading
  const listError = query !== '' ? results.isError : catalog.isError

  const close = () => {
    setOpen(false)
    setSearch('')
    setQuery('')
    if (searchDebounceRef.current) {
      clearTimeout(searchDebounceRef.current)
      searchDebounceRef.current = null
    }
    triggerRef.current?.focus()
  }

  return (
    <span className="contents" data-testid="queue-tag-filter">
      <button
        ref={triggerRef}
        type="button"
        onClick={() => setOpen(true)}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={activeCount > 0 ? `Tags, ${activeCount} active` : 'Filter by tags'}
        className={`px-2.5 md:px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
          activeCount > 0
            ? 'bg-[var(--theme-bg-panel)] text-[var(--theme-comic-accent)] border border-[var(--theme-comic-accent)]/40'
            : 'action-quiet'
        }`}
        data-testid="queue-tag-filter-trigger"
      >
        Tags
        {activeCount > 0 && (
          <span
            aria-hidden="true"
            className="ml-1.5 rounded-full bg-[var(--theme-primary-action)] px-1.5 text-[10px] font-black text-[var(--theme-primary-action-text)]"
          >
            {activeCount}
          </span>
        )}
      </button>

      <Modal
        isOpen={open}
        title="Filter by tags"
        onClose={close}
        id={panelId}
        returnFocusRef={triggerRef}
        data-testid="queue-tag-filter-panel"
      >
        <div className="space-y-4">
          <p className="text-xs font-semibold text-[var(--theme-text-muted)]" data-testid="queue-tag-filter-rule">
            {activeCount > 0
              ? 'Matching any selected tag. Series match through their own tags, unread issues, or reading lists.'
              : 'Select tags to show matching series. Matching any selected tag.'}
          </p>

          {limitNotice && (
            <p
              role="status"
              className="text-xs font-semibold text-[var(--theme-warning)]"
              data-testid="queue-tag-filter-limit"
            >
              {limitNotice}
            </p>
          )}

          {selectedIds.length > 0 && (
            <div className="space-y-2">
              <ul className="flex flex-wrap gap-1.5" aria-label="Selected tags">
                {selectedIds.map((tagId) => {
                  const identity = names.get(tagId)
                  return (
                    <li
                      key={tagId}
                      className="inline-flex min-h-11 items-center gap-1.5 rounded-full border border-[var(--theme-primary-action)] px-2.5 py-1 text-xs"
                      data-testid="queue-tag-filter-selected"
                    >
                      {identity?.color && (
                        <span
                          aria-hidden="true"
                          className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
                          style={{ backgroundColor: identity.color }}
                        />
                      )}
                      <span className="min-w-0 truncate font-bold text-[var(--theme-text-primary)]">
                        {identity?.name ?? `Tag ${tagId}`}
                      </span>
                      <button
                        type="button"
                        onClick={() => onToggleTag(tagId)}
                        aria-label={`Remove ${identity?.name ?? `tag ${tagId}`} tag filter`}
                        // Icon-only controls need a large hit target
                        // (FRONTEND_VISUAL_GRAMMAR, Icons); the old 14px
                        // target made unselection hard to hit (#8387).
                        className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                      >
                        <XMarkIcon className="h-4 w-4" aria-hidden="true" />
                      </button>
                    </li>
                  )
                })}
              </ul>
              <button
                type="button"
                onClick={onClearTags}
                className="action-quiet min-h-11 rounded-xl px-3 text-sm font-semibold"
                data-testid="queue-tag-filter-clear"
              >
                Clear tag filters
              </button>
            </div>
          )}

          <label className="block text-xs font-semibold text-[var(--theme-text-muted)]">
            Search tags
            <input
              type="search"
              value={search}
              onChange={(event) => handleSearchChange(event.target.value)}
              placeholder="Find a tag, like physical"
              className="mt-1 block min-h-11 w-full rounded-lg border border-[var(--theme-border)] bg-transparent px-3 text-base text-[var(--theme-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] md:text-sm"
              data-testid="queue-tag-filter-search"
            />
          </label>

          {listLoading ? (
            <p className="text-xs text-[var(--theme-text-muted)]" data-testid="queue-tag-filter-loading">
              Loading tags…
            </p>
          ) : listError ? (
            <p role="alert" className="text-xs font-semibold text-[var(--theme-error)]">
              Tag list failed to load.{' '}
              <button
                type="button"
                onClick={() => void (query !== '' ? results.refetch() : catalog.refetch())}
                className="underline font-bold"
              >
                Retry
              </button>
            </p>
          ) : listed.length === 0 ? (
            <p className="text-xs text-[var(--theme-text-muted)]" data-testid="queue-tag-filter-empty">
              {query !== ''
                ? `No tags match "${query}".`
                : 'You have no tags yet. Create a tag from any series or issue to filter by it here.'}
            </p>
          ) : (
            <ul
              className="max-h-64 space-y-1 overflow-y-auto"
              aria-label="Tags"
              data-testid="queue-tag-filter-options"
            >
              {listed.map((tag) => {
                const selected = tagIds.includes(tag.id)
                const disabled = !selected && atTagLimit
                return (
                  <li key={tag.id}>
                    <button
                      type="button"
                      onClick={() => onToggleTag(tag.id)}
                      disabled={disabled}
                      aria-pressed={selected}
                      className={`flex min-h-11 w-full items-center gap-2 rounded-lg border px-3 text-left text-sm font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${
                        selected
                          ? 'border-[var(--theme-primary-action)] bg-[var(--theme-primary-action)]/10 text-[var(--theme-text-primary)]'
                          : disabled
                            ? 'cursor-not-allowed border-[var(--theme-border)] text-[var(--theme-text-muted)] opacity-60'
                            : 'border-[var(--theme-border)] text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]'
                      }`}
                      data-testid="queue-tag-filter-option"
                    >
                      <span
                        aria-hidden="true"
                        className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
                        style={{ backgroundColor: tag.color }}
                      />
                      <span className="min-w-0 flex-1 truncate">{tag.name}</span>
                      {tag.scope === 'global' && (
                        <span className="shrink-0 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">
                          Global
                        </span>
                      )}
                    </button>
                  </li>
                )
              })}
            </ul>
          )}
        </div>
      </Modal>
    </span>
  )
}
