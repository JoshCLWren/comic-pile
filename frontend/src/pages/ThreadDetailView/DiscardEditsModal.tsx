import Modal from '../../components/Modal'

interface DiscardEditsModalProps {
  showDiscardPrompt: boolean
  setShowDiscardPrompt: (open: boolean) => void
  setIsEditOpen: (open: boolean) => void
}

/** Asks before the Edit Series dialog drops unsaved changes. */
export function DiscardEditsModal({
  showDiscardPrompt, setShowDiscardPrompt, setIsEditOpen,
}: DiscardEditsModalProps) {
  return (
    <Modal
      isOpen={showDiscardPrompt}
      title="Discard changes?"
      onClose={() => setShowDiscardPrompt(false)}
      data-testid="discard-edit-changes-dialog"
    >
      <div className="space-y-4">
        <p className="text-sm text-[var(--theme-text-muted)]">
          Your unsaved title, notes, creator, or issue changes will be discarded.
        </p>
        <div className="flex flex-col-reverse sm:flex-row gap-2 sm:justify-end">
          <button
            type="button"
            onClick={() => setShowDiscardPrompt(false)}
            className="min-h-11 sm:min-h-9 rounded-lg border border-[var(--theme-border)] px-4 py-2 text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors"
          >
            Keep editing
          </button>
          <button
            type="button"
            onClick={() => {
              setShowDiscardPrompt(false)
              setIsEditOpen(false)
            }}
            className="min-h-11 sm:min-h-9 rounded-lg bg-[var(--theme-danger)] px-4 py-2 text-xs font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-danger-hover)] transition-colors"
          >
            Discard changes
          </button>
        </div>
      </div>
    </Modal>
  )
}
