import { useState } from 'react'
import { ReadingPlanRecovery } from './ReadingPlanRecovery'

/**
 * The Plan's single Reading List authority, with a deliberate "change the
 * source" control (#6625). A delete-blocked Reading List links to the Plan
 * with `?relink=1`, which opens the control so it is reachable even when the
 * Plan has only one linked list.
 */
export function ReadingListAuthoritySection({
  planId,
  readingListId,
  initiallyOpen,
  onRecovered,
}: {
  planId: number
  readingListId: number
  initiallyOpen: boolean
  onRecovered: () => void
}) {
  const [open, setOpen] = useState(initiallyOpen)
  return (
    <section
      className="rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-4"
      aria-label="Reading List authority"
    >
      <h2 className="text-sm font-black text-[var(--theme-text-primary)]">
        Reading List authority
      </h2>
      <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
        This Plan follows Reading List #{readingListId}. Change that link without editing the
        list&apos;s issues.
      </p>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className="mt-3 min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)]"
      >
        {open ? 'Hide reading-order source' : 'Change reading-order source'}
      </button>
      {open && <ReadingPlanRecovery planId={planId} allowLinkedRelink onRecovered={onRecovered} />}
    </section>
  )
}
