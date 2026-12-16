import { useId, useLayoutEffect, useRef, useState } from 'react'

interface ReadingListSaveBarProps {
  dirty: boolean
  name: string
  saving: boolean
  saveFailed: boolean
  saved: boolean
  disabled?: boolean
  /** A wait-change confirmation is open for this save; the draft stays unsaved until it is answered. */
  confirming?: boolean
  /** The last save's failure text (cycle, stale write or transport), shown beside the actions. */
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
 * the inline controls. The trailing spacer tracks the bar's measured height, so
 * the fixed bar never covers the editor's final controls even when its actions
 * wrap on a narrow screen or a save error grows it (#6926). The measured height
 * is also published on the shell (`--reading-list-save-bar-height`, with the
 * `data-saving-bar-height` marker) so the page-level clearance in `layout.css`
 * keeps content after the editor (New releases, trailing builder alerts)
 * reachable at maximum scroll too. On phones the bar sits above the bottom nav
 * and the safe-area inset; from md up it is a card at the bottom right that
 * never reaches under the expanded sidebar. It owns no write path: both actions
 * call the builder's existing draft handlers.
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
  // only reflects the draft and in-flight state it is given.
  const saveDisabled = !dirty || !name.trim() || saving || disabled
  // Pressing Save or Discard disables the button while the outcome runs, which
  // drops keyboard focus to the page. When the outcome lands, put focus back on
  // the bar: on Save if it can be pressed again (a failure), else on the status
  // line (#6925). Discard leaves the draft clean, so the status line holds focus.
  const statusId = useId()
  const barRef = useRef<HTMLDivElement>(null)
  const [barHeight, setBarHeight] = useState<number | null>(null)
  useLayoutEffect(() => {
    const bar = barRef.current
    if (!bar) return undefined
    const measure = () => setBarHeight(bar.offsetHeight || null)
    measure()
    if (!('ResizeObserver' in window)) return undefined
    const observer = new ResizeObserver(measure)
    observer.observe(bar)
    return () => observer.disconnect()
  }, [])
  // #6926: the in-flow spacer only protects content inside the builder. Publish
  // the measured height on the shell so `layout.css` can add the same clearance
  // to the page for everything that follows the editor. The marker attribute
  // gates the rule, so the shell carries no clearance when the bar is gone;
  // both are removed on unmount.
  useLayoutEffect(() => {
    const shell = document.querySelector<HTMLElement>('[data-app-shell-ready]')
    if (!shell || barHeight === null) return undefined
    shell.dataset.savingBarHeight = 'true'
    shell.style.setProperty('--reading-list-save-bar-height', `${barHeight}px`)
    return () => {
      delete shell.dataset.savingBarHeight
      shell.style.removeProperty('--reading-list-save-bar-height')
    }
  }, [barHeight])
  const saveRef = useRef<HTMLButtonElement>(null)
  const statusRef = useRef<HTMLParagraphElement>(null)
  const refocusAfterSave = useRef(false)
  useLayoutEffect(() => {
    if (saving || confirming || !refocusAfterSave.current) return
    refocusAfterSave.current = false
    const target = saveRef.current && !saveRef.current.disabled ? saveRef.current : statusRef.current
    target?.focus({ preventScroll: true })
  }, [saving, confirming, saveDisabled, dirty])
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
    : dirty || confirming
      ? 'text-[var(--theme-warning)]'
      : saved && !saving
        ? 'text-[var(--theme-success)]'
        : 'text-[var(--theme-text-muted)]'
  return (
    <>
      <div
        ref={barRef}
        role="region"
        aria-label="Reading List save actions"
        data-testid="reading-list-save-bar"
        className="fixed inset-x-0 bottom-[calc(var(--mobile-nav-height)+env(safe-area-inset-bottom))] z-30 border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-2 shadow-[0_-4px_16px_color-mix(in_srgb,var(--theme-bg-page)_70%,transparent)] md:inset-x-auto md:bottom-[max(1rem,env(safe-area-inset-bottom))] md:right-4 md:w-[min(30rem,calc(100vw-20rem))] md:rounded-xl md:border md:px-4 md:py-3"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p id={statusId} ref={statusRef} tabIndex={-1} aria-live={saveFailed && !confirming ? 'assertive' : 'polite'} aria-atomic="true" className={`rounded text-xs font-bold focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${statusClass}`}>
            {status}
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => { refocusAfterSave.current = true; onDiscard() }}
              disabled={!dirty || saving || disabled}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-3 text-sm font-bold text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
            >
              Discard changes
            </button>
            <button
              ref={saveRef}
              type="button"
              aria-describedby={statusId}
              onClick={() => { refocusAfterSave.current = true; onSave() }}
              disabled={saveDisabled}
              className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] disabled:opacity-50"
            >
              Save changes
            </button>
          </div>
        </div>
        {error && (
          <div role="alert" data-testid="reading-list-save-bar-error" className="mt-2 space-y-2 text-sm text-[var(--theme-error)]">
            <p>{error}</p>
            {onRefresh && (
              <button
                type="button"
                onClick={() => { refocusAfterSave.current = true; onRefresh() }}
                className="min-h-10 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              >
                Refresh latest list
              </button>
            )}
          </div>
        )}
      </div>
      {/* The spacer adds the bar's own height plus a small gap below the last control; the class height covers the first paint. */}
      <div
        aria-hidden="true"
        data-testid="reading-list-save-bar-spacer"
        className="h-28 md:h-20"
        style={barHeight === null ? undefined : { height: `calc(${barHeight}px + 1rem)` }}
      />
    </>
  )
}
