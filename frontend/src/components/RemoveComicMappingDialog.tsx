import Modal from './Modal'
import type { UseComicIssueMapping } from '../hooks/useComicIssueMapping'

export function RemoveComicMappingDialog({ mapping, issueLabel }: { mapping: UseComicIssueMapping; issueLabel: string }) {
  return (
    <Modal
      isOpen={mapping.isRemoveDialogOpen}
      title="Remove ComicVine mapping?"
      onClose={mapping.closeRemoveDialog}
      data-testid="remove-comicvine-mapping-dialog"
    >
      <div className="space-y-4">
        <p className="text-sm text-[var(--theme-text-muted)]">
          This returns {issueLabel} to the &quot;Not mapped&quot; state. You can map it again
          later.
        </p>
        {mapping.removeMappingError && (
          <p role="alert" className="text-sm text-[var(--theme-danger)]">
            {mapping.removeMappingError}
          </p>
        )}
        <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
          <button
            type="button"
            onClick={mapping.closeRemoveDialog}
            disabled={mapping.isRemovingMapping}
            className="min-h-11 rounded-lg border border-[var(--theme-border)] px-4 py-2 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] disabled:opacity-50 sm:min-h-9"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => void mapping.handleRemoveMapping()}
            disabled={mapping.isRemovingMapping}
            className="min-h-11 rounded-lg bg-[var(--theme-danger)] px-4 py-2 text-xs font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-danger-hover)] disabled:opacity-50 sm:min-h-9"
          >
            {mapping.isRemovingMapping ? 'Removing…' : 'Remove mapping'}
          </button>
        </div>
      </div>
    </Modal>
  )
}
