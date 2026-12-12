import type { ReactNode } from 'react'

/** Draft/save lifecycle shown by the persistent Reading List action bar. */
export type ReadingListSaveState = 'clean' | 'dirty' | 'saving' | 'saved' | 'failed' | 'confirming'

interface StatusCopy {
  label: string
  tone: string
}

const STATUS: Record<ReadingListSaveState, StatusCopy> = {
  clean: { label: 'No unsaved changes', tone: 'text-[var(--theme-text-muted)]' },
  dirty: { label: 'Unsaved changes', tone: 'text-[var(--theme-warning)]' },
  saving: { label: 'Saving…', tone: 'text-[var(--theme-text-muted)]' },
  saved: { label: 'Saved', tone: 'text-[var(--theme-success)]' },
  failed: { label: 'Save failed', tone: 'text-[var(--theme-error)]' },
  confirming: {
    label: 'Confirm the waiting changes to save',
    tone: 'text-[var(--theme-warning)]',
  },
}

interface Props {
  /** Current draft/save lifecycle, derived from the existing save mutation. */
  state: ReadingListSaveState
  /** Whether the draft is valid and ready to submit right now. */
  canSave: boolean
  /** Whether the existing discard behavior can run right now. */
  canDiscard: boolean
  /** Runs the existing full-draft save mutation. */
  onSave: () => void
  /** Runs the existing draft discard behavior; never autosaves. */
  onDiscard: () => void
  /** Save feedback (cycle, stale write, transport error) kept in the viewport. */
  children?: ReactNode
}

/**
 * Viewport-persistent save surface for the canonical Reading List editor.
 *
 * The bar stays in flow at the end of the editor and sticks to the bottom of the
 * scrollport (above the mobile navigation) while any editor content remains
 * below it. It adds no request of its own: every state comes from the existing
 * draft and save mutation, and it exposes exactly one save path.
 */
export default function ReadingListSaveBar({
  state,
  canSave,
  canDiscard,
  onSave,
  onDiscard,
  children,
}: Props) {
  const status = STATUS[state]
  const saving = state === 'saving'
  return (
    <div
      role="region"
      aria-label="Reading List save actions"
      aria-busy={saving || undefined}
      data-testid="reading-list-save-bar"
      data-state={state}
      className="sticky bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))] z-30 space-y-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3 shadow-lg md:bottom-0"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p
          aria-live={state === 'dirty' || state === 'clean' ? 'off' : 'polite'}
          aria-atomic="true"
          className={`text-sm font-bold ${status.tone}`}
          data-testid="reading-list-save-status"
        >
          {status.label}
        </p>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            onClick={onSave}
            disabled={!canSave}
            className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)]"
          >
            {saving ? 'Saving…' : 'Save custom CBL'}
          </button>
          <button
            type="button"
            onClick={onDiscard}
            disabled={!canDiscard}
            className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)]"
          >
            Discard changes
          </button>
        </div>
      </div>
      {children}
    </div>
  )
}
