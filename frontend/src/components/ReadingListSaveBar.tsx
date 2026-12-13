import { useId } from 'react'

interface Props {
  /** The draft differs from the last server-confirmed list. */
  dirty: boolean
  /** Save is allowed now: dirty, named, idle and not awaiting confirmation. */
  canSave: boolean
  /** Discard is allowed now: the draft is dirty and no write is in flight. */
  canDiscard: boolean
  /** A save request is in flight. */
  saving: boolean
  /** The server asked for explicit confirmation of waiting changes. */
  needsConfirmation: boolean
  /** A name is required before the draft can be saved. */
  nameMissing: boolean
  /** Short, already-user-facing save failure (cycle, stale write or transport). */
  saveError: string | null
  /** The failure can be repaired by refreshing the authoritative list. */
  staleWrite: boolean
  onSave: () => void
  onDiscard: () => void
  onRefresh: () => void
}

/**
 * Viewport-persistent Save/Discard surface for the Reading List editor.
 *
 * It is fixed to the viewport rather than sticky inside the editor so a
 * 130-entry list, a middle page, or the whole-series skip controls can never
 * scroll the only save action out of reach. On phones it docks above the fixed
 * bottom navigation and its safe-area inset; from `md` up it floats at the
 * bottom-right, clear of the desktop sidebar.
 *
 * @param props - Draft state, save state and the existing editor actions.
 * @returns The persistent Reading List action bar.
 */
export default function ReadingListSaveBar({
  dirty,
  canSave,
  canDiscard,
  saving,
  needsConfirmation,
  nameMissing,
  saveError,
  staleWrite,
  onSave,
  onDiscard,
  onRefresh,
}: Props) {
  const statusId = useId()
  const status = saving
    ? 'Saving…'
    : needsConfirmation
      ? 'Confirm waiting changes to save'
      : saveError
        ? 'Save failed'
        : dirty
          ? 'Unsaved changes'
          : 'Saved'
  const statusTone = saveError && !saving
    ? 'text-[var(--theme-error)]'
    : dirty || needsConfirmation
      ? 'text-[var(--theme-warning)]'
      : 'text-[var(--theme-success)]'

  return (
    <div
      role="region"
      aria-label="Reading List save actions"
      data-testid="reading-list-save-bar"
      data-save-state={saving ? 'saving' : needsConfirmation ? 'confirming' : saveError ? 'failed' : dirty ? 'dirty' : 'saved'}
      className="fixed inset-x-0 bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))] z-30 border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 shadow-lg md:bottom-4 md:left-auto md:right-4 md:w-[min(36rem,calc(100vw-2rem))] md:rounded-xl md:border"
    >
      <div className="mx-auto flex max-w-lg flex-wrap items-center gap-x-3 gap-y-2 md:max-w-none">
        <div className="min-w-0 flex-1">
          <p
            id={statusId}
            aria-live="polite"
            data-testid="reading-list-save-status"
            className={`text-sm font-bold ${statusTone}`}
          >
            {status}
          </p>
          <p className="text-xs text-[var(--theme-text-muted)]">
            {nameMissing && dirty
              ? 'Add a name before saving.'
              : dirty
                ? 'Your edits stay on this page until you save or discard them.'
                : 'The list matches the last saved version.'}
          </p>
        </div>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <button
            type="button"
            data-testid="reading-list-discard-button"
            onClick={onDiscard}
            disabled={!canDiscard}
            className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50"
          >
            Discard changes
          </button>
          <button
            type="button"
            data-testid="reading-list-save-button"
            onClick={onSave}
            disabled={!canSave}
            aria-describedby={statusId}
            className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50"
          >
            {saving ? 'Saving…' : 'Save changes'}
          </button>
        </div>
      </div>
      {saveError && !needsConfirmation && (
        <div
          role="alert"
          className="mt-2 max-h-24 overflow-y-auto rounded-lg border border-[var(--theme-error)]/60 px-2 py-1 text-xs text-[var(--theme-error)]"
        >
          <p>{saveError}</p>
          {staleWrite && (
            <button
              type="button"
              onClick={onRefresh}
              className="mt-1 min-h-9 rounded-lg border border-[var(--theme-border)] px-2 font-bold text-[var(--theme-text-primary)] focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)]"
            >
              Refresh latest list
            </button>
          )}
        </div>
      )}
    </div>
  )
}
