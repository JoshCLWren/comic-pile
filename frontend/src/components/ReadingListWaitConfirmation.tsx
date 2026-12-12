import type { WaitConfirmationSummary } from '../utils/readingListConfirmationSummary'

interface Props {
  /** Bounded, intent-first copy derived from the exact server payload. */
  summary: WaitConfirmationSummary
  /** Whether the confirmed write is in flight. */
  isPending: boolean
  confirmLabel: string
  pendingLabel: string
  onCancel: () => void
  onConfirm: () => void
}

/**
 * Compact confirmation for a Reading List wait change.
 *
 * The dialog intentionally renders only grouped summary lines. The exact
 * server-provided predecessor payload stays with the caller and is sent back
 * unchanged on confirm; it is never expanded into per-issue dependency rows.
 * Actions live in a sticky footer so they remain reachable while the bounded
 * summary scrolls at extreme viewport sizes or accessibility zoom.
 *
 * @param props - Summary copy, pending state, labels and confirm/cancel handlers.
 * @returns The confirmation body, including both actions.
 */
export default function ReadingListWaitConfirmation({
  summary,
  isPending,
  confirmLabel,
  pendingLabel,
  onCancel,
  onConfirm,
}: Props) {
  return (
    <div className="space-y-3" data-testid="wait-confirmation">
      <p className="text-base font-bold leading-snug text-[var(--theme-text-primary)]">
        {summary.headline}
      </p>

      {summary.intentLines.length > 0 && (
        <div className="space-y-1 text-sm text-[var(--theme-text-primary)]">
          {summary.intentLines.map((line) => <p key={line}>{line}</p>)}
        </div>
      )}

      {summary.waitLines.length > 0 && (
        <section
          className="rounded-xl border border-[var(--theme-border)] p-3"
          aria-label="Waiting change summary"
        >
          <h3 className="text-xs font-bold uppercase tracking-wide text-[var(--theme-text-muted)]">
            Waiting changes
          </h3>
          <ul className="mt-1 space-y-1 text-sm text-[var(--theme-text-primary)]">
            {summary.waitLines.map((line) => <li key={line}>{line}</li>)}
          </ul>
        </section>
      )}

      {summary.cautionLines.length > 0 && (
        <ul className="space-y-1 text-xs text-[var(--theme-text-muted)]" aria-label="What this does not change">
          {summary.cautionLines.map((line) => <li key={line}>{line}</li>)}
        </ul>
      )}

      <div
        data-testid="wait-confirmation-actions"
        className="sticky bottom-0 -mx-4 -mb-4 flex flex-wrap justify-end gap-2 border-t border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 pt-3 pb-1 md:-mx-6 md:-mb-6 md:px-6"
      >
        <button
          type="button"
          onClick={onCancel}
          disabled={isPending}
          className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] disabled:opacity-50"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={onConfirm}
          disabled={isPending}
          className="min-h-11 rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] disabled:opacity-50"
        >
          {isPending ? pendingLabel : confirmLabel}
        </button>
      </div>
    </div>
  )
}
