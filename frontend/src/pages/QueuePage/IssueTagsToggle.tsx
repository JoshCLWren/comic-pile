import { useState } from 'react'
import { TagEditor } from '../../components/Tags/TagEditor'

/**
 * Issue-only tag editing inside Edit Series (#8260): a labeled Tags action on
 * the issue row expands the existing tag editor in place, scoped to this
 * issue only, without leaving the series workflow or nesting a modal. The
 * panel is `order-last` so it wraps below the issue row in the flex pill.
 */
export function IssueTagsToggle({ issueId, issueNumber }: { issueId: number; issueNumber: string | number }) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button
        type="button"
        onClick={() => setOpen((value) => !value)}
        aria-label={`Edit tags for issue #${issueNumber}`}
        aria-expanded={open}
        data-testid={`issue-tags-${issueId}`}
        className="min-h-[36px] md:min-h-[44px] px-2 text-[11px] font-bold text-[var(--theme-text-dim)] underline decoration-dotted underline-offset-2 hover:text-[var(--theme-comic-accent)]"
      >
        Tags
      </button>
      {open && (
        <div className="order-last w-full border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3">
          <p className="mb-2 text-xs font-semibold text-[var(--theme-text-muted)]">
            Issue #{issueNumber} tags (this issue only)
          </p>
          <TagEditor
            targetType="Issue"
            targetId={issueId}
            targetLabel={`#${issueNumber}`}
            isOpen
            onClose={() => setOpen(false)}
            variant="inline"
          />
        </div>
      )}
    </>
  )
}
