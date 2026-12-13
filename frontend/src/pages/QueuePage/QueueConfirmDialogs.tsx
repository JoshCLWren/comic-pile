import DeleteThreadDialog from './DeleteThreadDialog'
import RemoveThreadDialog from './RemoveThreadDialog'
import ShuffleQueueDialog from './ShuffleQueueDialog'
import type { useQueueThreadActions } from './useQueueThreadActions'

interface QueueConfirmDialogsProps {
  actions: ReturnType<typeof useQueueThreadActions>
  /** Rows currently queued; the shuffle offer needs at least two. */
  seriesCount: number
  shufflePending: boolean
}

/**
 * Row-action confirmation dialogs (`delete`, `remove`, `shuffle`).
 *
 * They are composed from the Queue route rather than inlined there so the
 * page stays a thin route composition under its 350-line boundary
 * (`QueuePage.composition.test.ts`). Wiring and dialog behavior are unchanged.
 */
export function QueueConfirmDialogs({
  actions,
  seriesCount,
  shufflePending,
}: QueueConfirmDialogsProps) {
  return (
    <>
      <DeleteThreadDialog
        thread={actions.pendingDeleteThread}
        isPending={actions.isDeletePending}
        error={actions.deleteError}
        onConfirm={() => void actions.confirmDelete()}
        onCancel={actions.cancelDelete}
      />

      <RemoveThreadDialog
        thread={actions.pendingRemoveThread}
        isPending={actions.isRemovePending}
        error={actions.removeError}
        onConfirm={() => void actions.confirmRemove()}
        onCancel={actions.cancelRemove}
      />

      <ShuffleQueueDialog
        isOpen={actions.isShuffleConfirmOpen}
        seriesCount={seriesCount}
        isPending={shufflePending}
        error={actions.shuffleError}
        onConfirm={() => void actions.confirmShuffle()}
        onCancel={actions.cancelShuffle}
      />
    </>
  )
}
