import { useState } from 'react'
import { useDebounce } from '../../hooks/useDebounce'
import { useTags } from '../../hooks/useTags'
import type { InheritanceSource, Tag } from '../../services/api-tags'
import { InheritanceSources } from './TagChips'
import { SectionTitle } from './SectionTitle'
import { formatSourceNames } from './sourceLabels'

/**
 * Cap on chips rendered in the picker at once. The catalog can hold every
 * global tag on the server, so an uncapped render buries the viewer's own
 * private tags (issue #6633); typing narrows the list instead.
 */
const MAX_VISIBLE_TAGS = 24

export interface TagPickerProps {
  /**
   * False while the consuming editor is closed; the catalog read waits for
   * the reader to open it (#4501).
   */
  enabled: boolean
  /** Ids of tags directly assigned to the target (rendered as "Added"). */
  directIds: ReadonlySet<number>
  /** Inheritance sources keyed by tag id, for tags effective via parents. */
  inheritedById: ReadonlyMap<number, InheritanceSource[]>
  isAdmin?: boolean
  /** True while an assignment triggered from the picker is in flight. */
  assignPending: boolean
  onAssign: (tag: Tag) => void
  onManage: (tag: Tag) => void
  /** Called when the reader follows a source link out of the picker. */
  onSourceNavigate: () => void
}

/**
 * "Add an existing tag" picker for the tag editor (issue #3032).
 *
 * The default view shows only the viewer's private tags; global tags join
 * the list once the viewer types a search, so adding a private tag never
 * means scrolling past the whole global catalog (issue #6633). Private tags
 * sort first within a search so they are never buried. Rendering is capped
 * at MAX_VISIBLE_TAGS chips — typing narrows rather than scrolls.
 */
export function TagPicker({
  enabled,
  directIds,
  inheritedById,
  isAdmin,
  assignPending,
  onAssign,
  onManage,
  onSourceNavigate,
}: TagPickerProps) {
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebounce(search, 250)
  const usable = useTags(debouncedSearch, enabled)
  const [expandedPickerSourcesTagId, setExpandedPickerSourcesTagId] = useState<
    number | null
  >(null)

  const searchActive = debouncedSearch.trim().length > 0
  const catalog = usable.data?.tags ?? []
  const orderedCatalog = [
    ...catalog.filter((tag) => tag.scope === 'private'),
    ...catalog.filter((tag) => tag.scope !== 'private'),
  ]
  const visibleTags = searchActive
    ? orderedCatalog
    : orderedCatalog.filter((tag) => tag.scope === 'private')
  const shownTags = visibleTags.slice(0, MAX_VISIBLE_TAGS)
  const hiddenTagCount = visibleTags.length - shownTags.length

  return (
    <section aria-label="Add an existing tag" className="min-w-0">
      <SectionTitle>Add an existing tag</SectionTitle>
      <input
        type="text"
        value={search}
        onChange={(event) => setSearch(event.target.value)}
        placeholder="Search your tags and global tags…"
        aria-label="Search tags"
        className="mt-2 w-full rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 text-sm text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
      />
      {!searchActive && (
        <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
          Showing your private tags — type to search global tags too.
        </p>
      )}
      <div className="mt-2">
        {usable.isPending ? (
          <p className="text-xs text-[var(--theme-text-muted)]">Searching…</p>
        ) : usable.isError ? (
          <p className="text-xs text-[var(--theme-text-muted)]">
            Tag search failed.{' '}
            <button
              type="button"
              onClick={() => void usable.refetch()}
              className="underline decoration-dotted underline-offset-2 hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Retry
            </button>
          </p>
        ) : visibleTags.length === 0 ? (
          <p className="text-xs text-[var(--theme-text-muted)]">
            {searchActive
              ? 'No matching tags.'
              : catalog.length > 0
                ? 'No private tags yet — type to search global tags.'
                : 'No tags yet — create your first private tag below.'}
          </p>
        ) : (
          <>
            <ul className="flex max-w-full flex-wrap gap-1.5">
              {shownTags.map((tag) => {
                const already = directIds.has(tag.id)
                const inheritedFrom = inheritedById.get(tag.id)
                return (
                  <li key={tag.id} className="min-w-0 max-w-full">
                    <span className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--theme-border)] px-2.5 py-1 text-xs text-[var(--theme-text-muted)]">
                      <span
                        aria-hidden="true"
                        className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
                        style={{ backgroundColor: tag.color }}
                      />
                      <span
                        title={tag.name}
                        className="min-w-0 truncate font-bold text-[var(--theme-text-primary)]"
                      >
                        {tag.name}
                      </span>
                      {tag.scope === 'global' && (
                        <span className="shrink-0 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">
                          Global
                        </span>
                      )}
                      {already ? (
                        <span className="shrink-0 text-[11px] text-[var(--theme-text-muted)]">
                          Added
                        </span>
                      ) : inheritedFrom ? (
                        // Already effective through inheritance (issues
                        // #3426, #4332): annotated, never offered as a plain
                        // Add so the viewer cannot silently double-tag, and
                        // the annotation discloses the real source links
                        // instead of being inert text.
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedPickerSourcesTagId((current) =>
                              current === tag.id ? null : tag.id,
                            )
                          }
                          aria-expanded={expandedPickerSourcesTagId === tag.id}
                          aria-label={`${
                            expandedPickerSourcesTagId === tag.id ? 'Hide' : 'Show'
                          } inheritance sources for tag ${tag.name}`}
                          title={`Inherited from ${formatSourceNames(inheritedFrom)}`}
                          className="shrink-0 font-semibold text-[11px] text-[var(--theme-text-muted)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                        >
                          Inherited
                        </button>
                      ) : (
                        <button
                          type="button"
                          onClick={() => onAssign(tag)}
                          disabled={assignPending}
                          className="shrink-0 font-bold underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
                        >
                          Add
                        </button>
                      )}
                      {(tag.scope === 'private' || isAdmin) && (
                        <button
                          type="button"
                          onClick={() => onManage(tag)}
                          aria-label={`Manage tag ${tag.name}`}
                          className="shrink-0 rounded-full px-1 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                        >
                          ⋯
                        </button>
                      )}
                    </span>
                    {inheritedFrom && expandedPickerSourcesTagId === tag.id && (
                      <InheritanceSources
                        tagName={tag.name}
                        sources={inheritedFrom}
                        onNavigate={onSourceNavigate}
                      />
                    )}
                  </li>
                )
              })}
            </ul>
            {hiddenTagCount > 0 && (
              <p className="mt-1 text-xs text-[var(--theme-text-muted)]">
                …and {hiddenTagCount} more — keep typing to narrow the list.
              </p>
            )}
          </>
        )}
      </div>
    </section>
  )
}
