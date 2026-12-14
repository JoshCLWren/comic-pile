import { useEffect, useRef } from 'react'

interface ReadingListSaveBarProps {
  dirty: boolean
  name: string
  saving: boolean
  saveFailed: boolean
  saved: boolean
  disabled?: boolean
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
 */
export default function ReadingListSaveBar({
  dirty,
  name,
  saving,
  saveFailed,
  saved,
  disabled = false,
  onSave,
  onDiscard,
}: ReadingListSaveBarProps) {
  // React state is not synchronous: a same-tick second activation still sees
  // the pre-render props. This ref is the actual duplicate-submit guard.
  const saveLock = useRef(false)
  useEffect(() => {
    if (!saving) saveLock.current = false
  }, [saving])
  const saveDisabled = !dirty || !name.trim() || saving || disabled
  const requestSave = () => {
    if (saveLock.current || saveDisabled) return
    saveLock.current = true
    onSave()
  }
  const status = saving
    ? 'Saving changes…'
    : saveFailed
      ? 'Save failed'
      : dirty
        ? 'Unsaved changes'
        : saved
          ? 'Changes saved'
          : 'No unsaved changes'
  const statusClass = saveFailed
    ? 'text-[var(--theme-error)]'
    : dirty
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
          <p aria-live={saveFailed ? 'assertive' : 'polite'} aria-atomic="true" className={`text-xs font-bold ${statusClass}`}>
            {status}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={onDiscard}
              disabled={!dirty || saving || disabled}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
            >
              Discard changes
            </button>
            <button
              type="button"
              onClick={requestSave}
              disabled={saveDisabled}
              className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
            >
              Save changes
            </button>
          </div>
        </div>
      </div>
      <div aria-hidden="true" data-testid="reading-list-save-bar-spacer" className="h-28 md:h-20" />
    </>
  )
}
