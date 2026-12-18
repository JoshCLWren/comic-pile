import { Link } from 'react-router-dom'
import type { CBLSourceReadingListRelationship } from '../services/api-cbl-sources'

interface CblAdoptionActionsProps {
  /** Exact ordered followed match; replaces a default new-list Add. */
  exactRelationship: CBLSourceReadingListRelationship | null
  /** Locally linked owned list for this source, when already committed. */
  ownedListId: number | null
  isCommitting: boolean
  commitBlocked: boolean
  commitBlockedReason: string | null
  pendingOverlapCount: number
  pendingOverlapNames: string
  commitError: string | null
  onOpenConfirm: () => void
  customizing: boolean
  onToggleCustomizing: () => void
  previewAvailable: boolean
}

/**
 * Primary adoption decision and the customization toggle (#6947).
 *
 * An exact ordered match the reader already follows opens that existing
 * Reading List by stable participation ID instead of offering a duplicate
 * new-list Add. Every other relationship keeps the explicit Add/Update
 * boundary, so a partial or reordered adaptation is never auto-linked.
 */
export function CblAdoptionActions({
  exactRelationship,
  ownedListId,
  isCommitting,
  commitBlocked,
  commitBlockedReason,
  pendingOverlapCount,
  pendingOverlapNames,
  commitError,
  onOpenConfirm,
  customizing,
  onToggleCustomizing,
  previewAvailable,
}: CblAdoptionActionsProps) {
  return (
    <div className="flex flex-wrap items-start gap-2">
      <div className="space-y-1">
        {exactRelationship && ownedListId === null ? (
          <>
            <Link
              to={`/reading-lists/${exactRelationship.reading_list_id}`}
              className="inline-flex min-h-11 items-center rounded-xl bg-[var(--theme-continuity-accent)] px-4 text-sm font-black text-[var(--theme-primary-action-text)] transition-all duration-200 hover:bg-[var(--theme-continuity-accent)]/80"
            >
              Open existing Reading List
            </Link>
            <p className="max-w-xs text-xs text-[var(--theme-text-muted)]">
              {exactRelationship.reading_list_name
                ? `Exact match for “${exactRelationship.reading_list_name}”.`
                : 'Exact match for your existing Reading List.'}{' '}
              Your saved customization and reading history stay in that list, so no new list is
              created.
            </p>
          </>
        ) : (
          <>
            <button
              type="button"
              onClick={onOpenConfirm}
              disabled={commitBlocked}
              aria-disabled={commitBlocked}
              aria-busy={isCommitting}
              title={commitBlockedReason ?? undefined}
              className={`min-h-11 rounded-xl px-4 text-sm font-black text-[var(--theme-primary-action-text)] transition-all duration-200 ${
                commitBlocked
                  ? 'bg-[var(--theme-border)] border border-[var(--theme-border)] text-[var(--theme-text-muted)] cursor-not-allowed'
                  : 'bg-[var(--theme-continuity-accent)] hover:bg-[var(--theme-continuity-accent)]/80'
              }`}
            >
              {isCommitting
                ? 'Saving Reading List…'
                : ownedListId !== null
                  ? 'Update this Reading List'
                  : 'Add to my reading lists'}
            </button>
            {commitBlockedReason && (
              <p className="max-w-xs text-xs text-[var(--theme-text-muted)] flex items-center gap-1">
                <span className="inline-block w-2 h-2 rounded-full bg-[var(--theme-warning)]"></span>
                {commitBlockedReason}
              </p>
            )}
            {!commitBlockedReason && pendingOverlapCount > 0 && (
              <p className="max-w-xs text-xs text-[var(--theme-warning)]">
                {pendingOverlapCount === 1
                  ? `Decide how ${pendingOverlapNames} should continue before adding this source.`
                  : `Decide how ${pendingOverlapCount} overlapping series should continue before adding this source.`}
              </p>
            )}
          </>
        )}
        {commitError && (
          <p role="alert" className="max-w-md text-sm text-[var(--theme-danger)] font-medium">
            {commitError}
          </p>
        )}
      </div>
      <button
        type="button"
        onClick={onToggleCustomizing}
        disabled={isCommitting || !previewAvailable}
        aria-expanded={customizing}
        className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] disabled:opacity-50"
      >
        {customizing ? 'Hide customization' : 'Customize'}
      </button>
    </div>
  )
}
