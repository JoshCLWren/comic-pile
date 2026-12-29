import { useState } from 'react'
import { useEffectiveTags, useUnassignTag } from '../../hooks/useTags'
import type { Tag, TagTargetType } from '../../services/api-tags'
import { TagChips } from './TagChips'
import { TagEditor } from './TagEditor'
import { TagInsightsDialog } from './TagInsightsDialog'
import { tagErrorMessage } from './tagErrors'
import { useAdminFlag } from './useAdminFlag'

export interface TagSectionProps {
  targetType: TagTargetType
  targetId: number
  /** Human-readable label for the target, e.g. a thread title. */
  targetLabel: string
  /** True when the viewer is an admin (global tags are admin-managed). */
  isAdmin?: boolean
  /** Eyebrow label for the section. */
  title?: string
  /**
   * Controlled editor visibility. Omit for the default internally managed
   * state; detail pages pass this to honor a `?tagEditor=` deep link from an
   * inherited-source link (issue #4332).
   */
  editorTrigger?: boolean
  editorOpen?: boolean
  /** Required with `editorOpen` so the page can reflect open/close in the URL. */
  onEditorOpenChange?: (open: boolean) => void
  /**
   * Group namespaced tags under human headings and collapse long groups
   * (#7540). The stored tag names are unchanged; only this view is grouped.
   */
  grouped?: boolean
  /** Maximum chips per group before a "+N more" expander (default 6). */
  collapseAfter?: number
  /**
   * Where direct-tag removal lives. `inline` (default) keeps the × on the read
   * chips; `editor` hides it there so × appears only in Edit tags mode (#7540).
   */
  removal?: 'inline' | 'editor'
  /**
   * Open the tag metadata view when a chip is activated. Roll enables it so a
   * tag is an entry point into its own stats and comic list.
   */
  tagInsights?: boolean
  /**
   * When provided, the "Edit tags" affordance delegates to this callback
   * instead of opening TagSection's own editor. Use this to route series tag
   * edits into the canonical Edit Series workflow without a second editor.
   */
  onEditRequest?: () => void
  /** Custom label for the edit affordance (default "Edit tags"). */
  editLabel?: string
}

/**
 * Tags block for issue, thread, and Roll views (issue #3032).
 *
 * Shows direct + inherited chips with source navigation and an edit affordance
 * that opens the inline editor without navigating away. The block is
 * content-sized and wraps, so it never destabilizes dense layouts like Roll.
 */
export function TagSection({
  targetType,
  targetId,
  targetLabel,
  isAdmin,
  title = 'Tags',
  editorTrigger = true,
  editorOpen,
  onEditorOpenChange,
  grouped = false,
  collapseAfter,
  removal = 'inline',
  tagInsights = false,
  onEditRequest,
  editLabel = 'Edit tags',
}: TagSectionProps) {
  const [internalEditorOpen, setInternalEditorOpen] = useState(false)
  const [insightsTag, setInsightsTag] = useState<Tag | null>(null)
  const open = editorOpen ?? internalEditorOpen
  const setOpen = (next: boolean) => {
    if (editorOpen === undefined) setInternalEditorOpen(next)
    onEditorOpenChange?.(next)
  }
  const [failure, setFailure] = useState<string | null>(null)
  const effective = useEffectiveTags(targetType, targetId)
  const unassign = useUnassignTag()
  const contextIsAdmin = useAdminFlag()
  const canManageGlobals = isAdmin ?? contextIsAdmin

  return (
    <div className="min-w-0 space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm font-bold text-[var(--theme-text-muted)]">
          {title}
        </span>
        {editorTrigger && <button
          type="button"
          onClick={() => {
            setFailure(null)
            if (onEditRequest) {
              onEditRequest()
            } else {
              setOpen(true)
            }
          }}
          className="rounded-lg border border-[var(--theme-border)] px-2.5 py-1 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          {editLabel}
        </button>}
      </div>
      {failure && (
        <p role="alert" className="text-xs font-semibold text-[var(--theme-danger)]">
          {failure}
        </p>
      )}
      <TagChips
        data={effective.data}
        isPending={effective.isPending}
        isError={effective.isError}
        canEdit={removal === 'inline'}
        canRemoveTag={(tag) => tag.scope === 'private' || canManageGlobals}
        onRemoveDirect={
          removal === 'inline'
            ? (tag) => {
                setFailure(null)
                void unassign
                  .mutateAsync({
                    id: tag.id,
                    data: { target_type: targetType, target_id: targetId },
                  })
                  .catch((error: unknown) => {
                    setFailure(tagErrorMessage(error, `Could not remove “${tag.name}”.`))
                  })
              }
            : undefined
        }
        onRetry={() => void effective.refetch()}
        groupTags={grouped}
        collapseAfter={collapseAfter}
        onTagClick={tagInsights ? setInsightsTag : undefined}
      />
      {insightsTag && (
        <TagInsightsDialog
          key={insightsTag.id}
          tag={insightsTag}
          onClose={() => setInsightsTag(null)}
        />
      )}
      {!onEditRequest && (
        <TagEditor
          targetType={targetType}
          targetId={targetId}
          targetLabel={targetLabel}
          isOpen={open}
          onClose={() => setOpen(false)}
          isAdmin={canManageGlobals}
        />
      )}
    </div>
  )
}
