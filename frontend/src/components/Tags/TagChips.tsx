import { useId, useState } from 'react'
import type { ReactNode } from 'react'
import { XMarkIcon } from '@heroicons/react/24/outline'
import { Link, useLocation } from 'react-router-dom'
import type {
  EffectiveTag,
  EffectiveTagsResponse,
  InheritanceSource,
  Tag,
} from '../../services/api-tags'
import { sourceLabel } from './sourceLabels'
import {
  sourceRoute,
  sourceTagEditorPath,
  sourceTagEditorTarget,
  tagEditorSearch,
} from './sourceNavigation'
import { describeTagName, TAG_GROUP_ORDER } from './tagGrouping'

/**
 * Tag color dot. Sized to match the tag-color dots used elsewhere in the
 * reading surfaces (h-2.5 w-2.5) so the tag's identity color stays scannable
 * next to the bold name (issue #3393).
 */
function ColorDot({ color, label }: { color: string; label: string }) {
  return (
    <span
      aria-hidden="true"
      title={label}
      className="inline-block h-2.5 w-2.5 shrink-0 rounded-full"
      style={{ backgroundColor: color }}
    />
  )
}

/**
 * Tag identity inside a chip: color dot plus name.
 *
 * When the hosting surface offers a details view the identity becomes a real
 * button, while any remove affordance stays a sibling control so the two
 * actions never nest.
 */
function ChipIdentity({
  tag,
  name,
  onTagClick,
}: {
  tag: Tag
  name: string
  onTagClick?: (tag: Tag) => void
}) {
  const dot = <ColorDot color={tag.color} label={name} />
  const label = <span className="min-w-0 truncate">{name}</span>
  if (!onTagClick) {
    return (
      <>
        {dot}
        {label}
      </>
    )
  }
  return (
    <button
      type="button"
      onClick={() => onTagClick(tag)}
      title={`View details for ${name}`}
      aria-label={`View details for tag ${name}`}
      className="inline-flex min-w-0 items-center gap-1.5 rounded-sm text-left transition-colors hover:text-[var(--theme-comic-accent)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
    >
      {dot}
      {label}
    </button>
  )
}

/**
 * Source list for inherited tags (issues #3032, #3428, #3431, #3557, #4332).
 *
 * Each entry carries a reader-facing label and every navigable source is a
 * genuine link to the source, opening its tag editor when supported. For an
 * editor on the current page, the destination swaps in the
 * `tagEditor` request so following it opens the source's editor instead of
 * re-entering the same page with no visible effect (issue #3428). Labels use
 * human nouns, never backend type names.
 */
export function InheritanceSources({
  tagName,
  sources,
  onNavigate,
}: {
  tagName: string
  sources: InheritanceSource[]
  /** Called when a source link is activated so a hosting dialog can close. */
  onNavigate?: () => void
}) {
  const location = useLocation()
  return (
    <ul className="mt-1 flex flex-wrap gap-1 pl-2" aria-label={`Sources for ${tagName}`}>
      {sources.map((source) => {
        const label = sourceLabel(source)
        const route = sourceRoute(source)
        const editorPath = sourceTagEditorPath(source)
        const editsCurrentPage = editorPath !== null && route === location.pathname
        return (
          <li key={`${source.target_type}:${source.target_id}`}>
            {route ? (
              <Link
                to={
                  editsCurrentPage
                    ? `${route}${tagEditorSearch(
                        location.search,
                        sourceTagEditorTarget(source),
                      )}`
                    : (editorPath ?? route)
                }
                replace={editsCurrentPage}
                onClick={onNavigate}
                aria-label={`${editsCurrentPage ? 'Edit tags on' : 'Open'} ${label}`}
                title={`${editsCurrentPage ? 'Edit tags on' : 'Open'} ${label}`}
                className="block max-w-full truncate rounded-lg border border-[var(--theme-border)] px-2 py-0.5 text-[11px] font-semibold text-[var(--theme-text-muted)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              >
                {label}
              </Link>
            ) : (
              <span
                className="block max-w-full truncate rounded-lg border border-[var(--theme-border)] px-2 py-0.5 text-[11px] text-[var(--theme-text-muted)]"
                title={label}
              >
                {label}
              </span>
            )}
          </li>
        )
      })}
    </ul>
  )
}

interface DirectChipProps {
  tag: Tag
  /** Reader-facing name; grouped lists strip a category prefix (#7540). */
  displayName?: string
  canEdit: boolean
  onRemove?: (tag: Tag) => void
  /** Open the tag metadata view when the surface offers one. */
  onTagClick?: (tag: Tag) => void
  /** Inheritance sources beyond the queried object itself, if any. */
  extraSources?: InheritanceSource[]
  /** Called when a source link is activated so a hosting dialog can close. */
  onSourceNavigate?: () => void
}

/**
 * Direct tag chip (issue #3393).
 *
 * The pill carries only the tag identity — color dot plus name, bold in the
 * primary text color — so the name never competes with state metadata for
 * width. Scope ("Global") and inheritance counts render beside the pill in a
 * wrapping row: when space runs out they wrap to their own line instead of
 * truncating the name. The remove affordance stays inside the pill because it
 * is the chip's own action, not descriptive state.
 */
function DirectChip({ tag, displayName, canEdit, onRemove, onTagClick, extraSources, onSourceNavigate }: DirectChipProps) {
  const [expanded, setExpanded] = useState(false)
  const hasExtraSources = !!extraSources && extraSources.length > 0
  const name = displayName ?? tag.name

  return (
    <li className="min-w-0 max-w-full">
      <div className="flex max-w-full flex-wrap items-center gap-1">
        <span
          title={name}
          className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2.5 py-1 text-sm font-bold text-[var(--theme-text-primary)]"
        >
          <ChipIdentity tag={tag} name={name} onTagClick={onTagClick} />
          {canEdit && onRemove && (
            <button
              type="button"
              onClick={() => onRemove(tag)}
              aria-label={`Remove tag ${name}`}
              className="shrink-0 rounded-full px-1 text-[11px] text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-danger)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              <XMarkIcon className="h-4 w-4" aria-hidden="true" />
            </button>
          )}
        </span>
        {tag.scope === 'global' && (
          <span className="shrink-0 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">
            Global
          </span>
        )}
        {hasExtraSources && (
          <button
            type="button"
            onClick={() => setExpanded((value) => !value)}
            aria-expanded={expanded}
            aria-label={`${expanded ? 'Hide' : 'Show'} additional sources for tag ${name}`}
            className="shrink-0 text-[11px] font-semibold text-[var(--theme-text-muted)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
          >
            +{extraSources.length} inherited
          </button>
        )}
      </div>
      {expanded && hasExtraSources && (
        <InheritanceSources
          tagName={name}
          sources={extraSources}
          onNavigate={onSourceNavigate}
        />
      )}
    </li>
  )
}

interface InheritedChipProps {
  entry: EffectiveTag
  /** Reader-facing name; grouped lists strip a category prefix (#7540). */
  displayName?: string
  onTagClick?: (tag: Tag) => void
  onSourceNavigate?: () => void
}

/**
 * Read-only inherited tag with every inheritance source exposed (issue #3393).
 * A tag inherited through several paths appears once with all of its sources
 * retained, so removing one source never misleadingly implies the tag will
 * disappear. Sources link to the object that directly holds the assignment,
 * where an authorized user can edit or remove it.
 *
 * The pill carries only the tag identity — color dot plus name, bold in the
 * primary text color on the panel background — so inherited tags read as
 * clearly as direct ones. The dashed border plus the textual "Inherited"
 * marker (rendered beside the pill, not inside it) keeps the distinction
 * visible without relying on color perception and without stealing width
 * from the name.
 */
function InheritedChip({ entry, displayName, onTagClick, onSourceNavigate }: InheritedChipProps) {
  const [expanded, setExpanded] = useState(false)
  const { tag, sources } = entry
  const name = displayName ?? tag.name

  return (
    <li className="min-w-0 max-w-full">
      <div className="flex max-w-full flex-wrap items-center gap-1">
        <span
          title={name}
          className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-dashed border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-2.5 py-1 text-sm font-bold text-[var(--theme-text-primary)]"
        >
          <ChipIdentity tag={tag} name={name} onTagClick={onTagClick} />
        </span>
        <span className="shrink-0 text-[10px] font-bold uppercase tracking-wider text-[var(--theme-text-muted)]">
          Inherited
        </span>
        <button
          type="button"
          onClick={() => setExpanded((value) => !value)}
          aria-expanded={expanded}
          aria-label={`${expanded ? 'Hide' : 'Show'} sources for inherited tag ${name}`}
          className="shrink-0 text-[11px] font-semibold text-[var(--theme-text-muted)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          via {sources.length} {sources.length === 1 ? 'source' : 'sources'}
        </button>
      </div>
      {expanded && (
        <InheritanceSources
          tagName={name}
          sources={sources}
          onNavigate={onSourceNavigate}
        />
      )}
    </li>
  )
}

type ChipItem =
  | {
      kind: 'direct'
      tag: Tag
      extraSources?: InheritanceSource[]
    }
  | {
      kind: 'inherited'
      entry: EffectiveTag
    }

function chipItemName(item: ChipItem): string {
  return item.kind === 'direct' ? item.tag.name : item.entry.tag.name
}

interface ChipGroup {
  key: string
  heading: string
  items: ChipItem[]
}

/**
 * Bucket chips by their display group, preserving direct-before-inherited
 * order inside each group. Known categories keep a fixed order; anything
 * unrecognized falls to the last catch-all group.
 */
function groupChipItems(items: ChipItem[]): ChipGroup[] {
  const groups = new Map<string, ChipGroup>()
  for (const item of items) {
    const { groupKey, heading } = describeTagName(chipItemName(item))
    const group = groups.get(groupKey) ?? { key: groupKey, heading, items: [] }
    group.items.push(item)
    groups.set(groupKey, group)
  }
  const rank = (key: string) => {
    const index = TAG_GROUP_ORDER.findIndex((group) => group === key)
    return index === -1 ? TAG_GROUP_ORDER.length : index
  }
  return [...groups.values()].sort((left, right) => rank(left.key) - rank(right.key))
}

interface TagGroupProps {
  heading: string
  items: ChipItem[]
  collapseAfter: number
  renderChip: (item: ChipItem) => ReactNode
}

/**
 * One headed chip group that collapses past `collapseAfter` entries (#7540).
 *
 * The expander is a real button with `aria-expanded` and `aria-controls`, so
 * the chips it reveals stay reachable by keyboard and are announced as one
 * expanding region rather than a silent layout change.
 */
function TagGroup({ heading, items, collapseAfter, renderChip }: TagGroupProps) {
  const [expanded, setExpanded] = useState(false)
  const listId = useId()
  const collapsible = items.length > collapseAfter
  const visible = collapsible && !expanded ? items.slice(0, collapseAfter) : items

  return (
    <div className="min-w-0 space-y-1">
      <h4 className="text-xs font-bold text-[var(--theme-text-muted)]">{heading}</h4>
      <ul id={listId} aria-label={heading} className="flex max-w-full flex-wrap gap-1.5">
        {visible.map(renderChip)}
      </ul>
      {collapsible && (
        <button
          type="button"
          aria-expanded={expanded}
          aria-controls={listId}
          onClick={() => setExpanded((value) => !value)}
          className="rounded-lg px-1.5 py-0.5 text-[11px] font-semibold text-[var(--theme-text-muted)] underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          {expanded ? 'Show fewer' : `+${items.length - collapseAfter} more`}
        </button>
      )}
    </div>
  )
}

export interface TagChipsProps {
  data?: EffectiveTagsResponse
  isPending?: boolean
  isError?: boolean
  /** True when the viewer may edit direct assignments on this target. */
  canEdit?: boolean
  onRemoveDirect?: (tag: Tag) => void
  /**
   * Whether the remove affordance is offered for a direct tag. Defaults to
   * true: callers pass false for tags the viewer may not mutate (e.g. global
   * tags for non-admins) so editing appears only where authorized.
   */
  canRemoveTag?: (tag: Tag) => boolean
  onRetry?: () => void
  label?: string
  /** Called when an inheritance-source link is activated. */
  onSourceNavigate?: () => void
  /**
   * Called when a chip's tag identity is activated. Surfaces that offer a tag
   * metadata view pass this; omit it and the chips stay display-only.
   */
  onTagClick?: (tag: Tag) => void
  /**
   * Group namespaced tags under human headings (#7540). Character and team
   * tags lose their `character:`/`team:` prefix; other tags keep their stored
   * name under one catch-all heading.
   */
  groupTags?: boolean
  /** Maximum chips per group before a "+N more" expander. Defaults to 6. */
  collapseAfter?: number
}

/**
 * Direct + inherited tag chips for one target (issue #3032, issue #3393).
 *
 * The chip pill is the tag's identity only: color dot plus name, bold in the
 * primary text color, so tags stay highly visible. Direct tags render as
 * solid chips; inherited tags render as dashed chips with an expandable source
 * list that navigates to each contributing object. State metadata — "Global",
 * "Inherited", source counts — renders beside the pill in a wrapping row, so
 * it never competes with the name for space; when the row runs out of width
 * the state wraps below instead of truncating the name. Editing affordances
 * appear only for direct assignments when `canEdit` is true — inherited tags
 * are always read-only on the child.
 */
export function TagChips({
  data,
  isPending,
  isError,
  canEdit,
  onRemoveDirect,
  canRemoveTag,
  onRetry,
  label = 'Tags',
  onSourceNavigate,
  onTagClick,
  groupTags = false,
  collapseAfter = 6,
}: TagChipsProps) {
  // A failed load is reported before the empty state: a query that errored with
  // no cached data has not been shown to be tagless, and the viewer needs the
  // retry affordance rather than a misleading "No tags yet."
  if (isPending) {
    return (
      <section aria-label={label} className="min-w-0">
        <p className="text-xs text-[var(--theme-text-muted)]">Loading tags…</p>
      </section>
    )
  }

  if (isError) {
    return (
      <section aria-label={label} className="min-w-0">
        <p className="text-xs text-[var(--theme-text-muted)]">
          Tags could not be loaded.{' '}
          {onRetry && (
            <button
              type="button"
              onClick={onRetry}
              className="underline decoration-dotted underline-offset-2 transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Retry
            </button>
          )}
        </p>
      </section>
    )
  }

  if (!data) {
    return (
      <section aria-label={label} className="min-w-0">
        <p className="text-xs text-[var(--theme-text-muted)]">No tags yet.</p>
      </section>
    )
  }

  const selfKey = `${data.target_type}:${data.target_id}`
  const byTagId = new Map(data.effective_tags.map((entry) => [entry.tag.id, entry]))
  // Never show the same tag twice (issue #3426): an inherited entry whose tag
  // already renders as a direct chip is folded into that chip's source list
  // instead of rendering a second dashed chip beside it.
  const directTagIds = new Set(data.direct_tags.map((tag) => tag.id))
  const inherited = data.effective_tags.filter(
    (entry) => !entry.direct && !directTagIds.has(entry.tag.id),
  )

  const items: ChipItem[] = [
    ...data.direct_tags.map((tag) => ({
      kind: 'direct' as const,
      tag,
      extraSources: byTagId
        .get(tag.id)
        ?.sources.filter(
          (source) => `${source.target_type}:${source.target_id}` !== selfKey,
        ),
    })),
    ...inherited.map((entry) => ({ kind: 'inherited' as const, entry })),
  ]

  const renderChip = (item: ChipItem) => {
    // Grouped lists carry the category in the heading, so the chip drops the
    // prefix. Flat lists keep the stored name verbatim.
    const displayName = groupTags ? describeTagName(chipItemName(item)).displayName : undefined
    return item.kind === 'direct' ? (
      <DirectChip
        key={`direct:${item.tag.id}`}
        tag={item.tag}
        displayName={displayName}
        canEdit={!!canEdit && (canRemoveTag ? canRemoveTag(item.tag) : true)}
        onRemove={onRemoveDirect}
        onTagClick={onTagClick}
        extraSources={item.extraSources}
        onSourceNavigate={onSourceNavigate}
      />
    ) : (
      <InheritedChip
        key={`inherited:${item.entry.tag.id}`}
        entry={item.entry}
        displayName={displayName}
        onTagClick={onTagClick}
        onSourceNavigate={onSourceNavigate}
      />
    )
  }

  return (
    <section aria-label={label} className="min-w-0">
      {data.effective_tags.length === 0 ? (
        <p className="text-xs text-[var(--theme-text-muted)]">No tags yet.</p>
      ) : groupTags ? (
        <div className="min-w-0 space-y-2">
          {groupChipItems(items).map((group) => (
            <TagGroup
              key={group.key}
              heading={group.heading}
              items={group.items}
              collapseAfter={collapseAfter}
              renderChip={renderChip}
            />
          ))}
        </div>
      ) : (
        <ul className="flex max-w-full flex-wrap gap-1.5">{items.map(renderChip)}</ul>
      )}
    </section>
  )
}
