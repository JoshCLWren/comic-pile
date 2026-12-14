
interface ReadingListSaveBarProps {
  dirty: boolean
  name: string
  saving: boolean
  saveFailed: boolean
  saved: boolean
  disabled?: boolean
  /** A wait-change confirmation is open; the draft stays unsaved until it is answered. */
  confirming?: boolean
  /** Text for the last save failure (cycle, stale write or transport), shown beside the actions. */
  error?: string | null
  /** Offered with a stale-write error: reloads the authoritative list without dropping the draft. */
  onRefresh?: () => void
  onSave: () => void
  onDiscard: () => void
}

/**
 * Viewport-persistent Save/Discard surface for the Reading List editor.
 *
 * It is fixed to the viewport instead of sticky inside the scrolling editor, so
 * an edit made on any page of a long list can be kept without scrolling back to
 * the inline controls. The trailing spacer keeps the fixed bar from covering
 * the editor's final controls. It owns no write path: both actions call the
 * builder's existing draft handlers.
 *
 * Every save outcome is rendered here, beside the control that triggered it:
 * the live status, the last failure text and, for a stale write, the explicit
 * refresh that adopts the authoritative server version (#6924).
 */
export default function ReadingListSaveBar({
  dirty,
  name,
  saving,
  saveFailed,
  saved,
  disabled = false,
  confirming = false,
  error = null,
  onRefresh,
  onSave,
  onDiscard,
}: ReadingListSaveBarProps) {
  // The owning editor guards same-tick duplicate submissions: this surface
  // only reflects the draft and in-flight state it is given. While the waiting
  // changes need confirmation the unresolved first write must not be repeated.
  const saveDisabled = !dirty || !name.trim() || saving || disabled || confirming
  const status = saving
    ? 'Saving changes…'
    : confirming
      ? 'Confirm the waiting changes to save'
      : saveFailed
        ? 'Save failed'
        : dirty
          ? 'Unsaved changes'
          : saved
            ? 'Changes saved'
            : 'No unsaved changes'
  const statusClass = saveFailed && !confirming
    ? 'text-[var(--theme-error)]'
    : confirming || dirty
      ? 'text-[var(--theme-warning)]'
      : saved && !saving
        ? 'text-[var(--theme-success)]'
        : 'text-[var(--theme-text-muted)]'
  return (
    <>
      <div
        role="region"
        aria-label="Reading List save actions"
        data-testid="reading-list-save-bar"
        className="fixed inset-x-0 bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))] z-30 border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 shadow-[0_-4px_16px_color-mix(in_srgb,var(--theme-bg-page)_70%,transparent)] md:inset-x-auto md:bottom-4 md:right-4 md:w-[min(30rem,calc(100vw-2rem))] md:rounded-xl md:border md:px-4 md:py-3"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p aria-live={saveFailed && !confirming ? 'assertive' : 'polite'} aria-atomic="true" className={`text-xs font-bold ${statusClass}`}>
            {status}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={onDiscard}
              disabled={!dirty || saving || disabled}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
            >
              Discard changes
            </button>
            <button
              type="button"
              onClick={onSave}
              disabled={saveDisabled}
              className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
            >
              Save changes
            </button>
          </div>
        </div>
        {error && (
          <div
            role="alert"
            data-testid="reading-list-save-bar-error"
            className="mt-2 space-y-2 border-t border-[var(--theme-border)] pt-2"
          >
            <p className="text-sm text-[var(--theme-error)]">{error}</p>
            {onRefresh && (
              <button
                type="button"
                onClick={onRefresh}
                className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              >
                Refresh latest list
              </button>
            )}
          </div>
        )}
      </div>
      <div
        aria-hidden="true"
        data-testid="reading-list-save-bar-spacer"
        className={error ? 'h-44 md:h-32' : 'h-28 md:h-20'}
      />
    </>
  )
}
