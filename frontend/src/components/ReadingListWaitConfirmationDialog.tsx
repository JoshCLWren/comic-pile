import Modal from './Modal'
import ReadingListWaitConfirmation from './ReadingListWaitConfirmation'
import type {
  CustomCBLEntry,
  CustomCBLWrite,
  ReadingListMode,
  ReadingListPredecessorChange,
} from '../services/api-custom-cbl'
import { summarizeWaitConfirmation } from '../utils/readingListConfirmationSummary'

interface Props {
  /** Exact server payload for the pending save, or null when no save needs confirmation. */
  changes: ReadingListPredecessorChange[] | null
  /** Exact server payload for the pending Undo, or null when no Undo needs confirmation. */
  undoChanges: ReadingListPredecessorChange[] | null
  /** Current draft entries. */
  entries: CustomCBLEntry[]
  /** Saved entries the draft is based on. */
  previousEntries: CustomCBLEntry[]
  /** Pending ordinary-save Undo payload, when one exists. */
  undoPayload: CustomCBLWrite | null
  /** Draft strict/loose mode the save would write. */
  mode: ReadingListMode
  /** Persisted strict/loose mode the draft is based on. */
  previousMode: ReadingListMode
  listName: string
  savePending: boolean
  undoPending: boolean
  onCancelSave: () => void
  onConfirmSave: () => void
  onCancelUndo: () => void
  onConfirmUndo: () => void
}

/**
 * Both wait-confirmation dialogs for the Reading List editor.
 *
 * The exact predecessor payloads are passed through untouched; only bounded,
 * grouped copy reaches the reader. Extracting the dialogs keeps the editor file
 * within its size ratchet while sharing the same summary behavior between save
 * and Undo.
 *
 * @param props - Exact payloads, draft context and confirm/cancel handlers.
 * @returns The save and Undo confirmation dialogs.
 */
export default function ReadingListWaitConfirmationDialog({
  changes,
  undoChanges,
  entries,
  previousEntries,
  undoPayload,
  mode,
  previousMode,
  listName,
  savePending,
  undoPending,
  onCancelSave,
  onConfirmSave,
  onCancelUndo,
  onConfirmUndo,
}: Props) {
  const saveSummary = changes
    ? summarizeWaitConfirmation({ changes, entries, previousEntries, listName, modeChanged: mode !== previousMode })
    : null
  const undoSummary = undoChanges
    ? summarizeWaitConfirmation({
      changes: undoChanges,
      entries: undoPayload?.entry_intents
        ? entries.map((entry) => ({
          ...entry,
          skipped: undoPayload.entry_intents?.[entry.issue_id]?.skipped ?? entry.skipped,
        }))
        : entries,
      previousEntries: entries,
      listName,
      direction: 'undo',
      // Undo restores the pre-save list, so it changes the wait mode exactly
      // when that restored mode differs from the mode now saved.
      modeChanged: undoPayload?.mode !== undefined && undoPayload.mode !== previousMode,
    })
    : null

  return (
    <>
      <Modal
        isOpen={changes !== null}
        title="Confirm waiting changes"
        onClose={onCancelSave}
      >
        {saveSummary && (
          <ReadingListWaitConfirmation
            summary={saveSummary}
            isPending={savePending}
            confirmLabel="Confirm and save"
            pendingLabel="Saving…"
            onCancel={onCancelSave}
            onConfirm={onConfirmSave}
          />
        )}
      </Modal>
      <Modal
        isOpen={undoChanges !== null}
        title="Confirm undo waiting changes"
        onClose={onCancelUndo}
      >
        {undoSummary && (
          <ReadingListWaitConfirmation
            summary={undoSummary}
            isPending={undoPending}
            confirmLabel="Confirm and restore"
            pendingLabel="Restoring…"
            onCancel={onCancelUndo}
            onConfirm={onConfirmUndo}
          />
        )}
      </Modal>
    </>
  )
}
