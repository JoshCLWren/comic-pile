import { useEffect, useRef, useState } from 'react'
import { TagEditor } from './TagEditor'

interface SeriesTagsSectionProps {
  threadId: number
  title: string
  /** Open the editor immediately (Edit tags affordance / inherited-source link). */
  autoOpen?: boolean
  /** Called when inherited-source navigation leaves this workflow. */
  onClose: () => void
}

/**
 * Canonical series Tags section inside Edit Series (#8260). The editor mounts
 * only when opened, so opening Edit Series for ordinary field edits does not
 * fetch the tag catalog or effective tags. Tag changes save immediately;
 * Cancel discards only unsaved series field changes.
 */
export function SeriesTagsSection({ threadId, title, autoOpen = false, onClose }: SeriesTagsSectionProps) {
  const [open, setOpen] = useState(autoOpen)
  const sectionRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    if (autoOpen) setOpen(true)
  }, [autoOpen])

  useEffect(() => {
    if (!autoOpen || !open) return
    sectionRef.current?.scrollIntoView({ block: 'start' })
    sectionRef.current?.querySelector<HTMLElement>('input')?.focus()
  }, [autoOpen, open])

  return (
    <div ref={sectionRef} className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="space-y-1">
          <h3 className="text-sm font-medium text-[var(--theme-text-dim)]">Tags</h3>
          <p className="text-xs text-[var(--theme-text-muted)]">
            Tag changes save immediately. Cancel discards only unsaved series field changes.
          </p>
        </div>
        <button
          type="button"
          onClick={() => setOpen((value) => !value)}
          aria-expanded={open}
          aria-label={open ? 'Hide series tags' : 'Edit series tags'}
          className="rounded-lg border border-[var(--theme-border)] px-2.5 py-1 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
        >
          {open ? 'Hide tags' : 'Edit tags'}
        </button>
      </div>
      {open && (
        <TagEditor
          targetType="Thread"
          targetId={threadId}
          targetLabel={title}
          isOpen
          onClose={onClose}
          variant="inline"
        />
      )}
    </div>
  )
}
