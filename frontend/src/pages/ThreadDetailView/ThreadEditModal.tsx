import { useEffect, useRef, useState, type ChangeEvent, type FormEvent, type RefObject } from 'react'
import type { QueryClient } from '@tanstack/react-query'
import Modal from '../../components/Modal'
import { invalidateAfterIssueEdit } from '../../query/cacheEffects'
import { useEffectiveTags } from '../../hooks/useTags'
import type { Thread } from '../../types'
import { IssueToggleList, type IssueToggleListHandle } from '../QueuePage/IssueToggleList'
import { CreatorInput } from '../QueuePage/QueueModals'
import type { QueueFormState } from '../QueuePage/types'
import { TagChips } from '../../components/Tags/TagChips'
import { TagEditor } from '../../components/Tags/TagEditor'

interface ThreadEditModalProps {
  thread: Thread
  client: QueryClient
  isEditOpen: boolean
  editForm: QueueFormState
  setEditForm: (form: QueueFormState) => void
  editError: string | null
  editNotesId: string
  issueToggleListRef: RefObject<IssueToggleListHandle | null>
  updateMutation: { isPending: boolean }
  handleEditClose: () => void
  handleEditSubmit: (event: FormEvent) => void
  setIsDependencyOpen: (open: boolean) => void
  setHasPendingIssueEdits: (pending: boolean) => void
  /** Open the series tag editor as soon as the modal opens (inherited-source deep link). */
  openSeriesTagsOnOpen?: boolean
}

/** The Edit Series dialog: title, issues remaining, notes, creators, and issues. */
export function ThreadEditModal({
  thread, client, isEditOpen, editForm, setEditForm, editError, editNotesId, issueToggleListRef,
  updateMutation, handleEditClose, handleEditSubmit, setIsDependencyOpen, setHasPendingIssueEdits,
  openSeriesTagsOnOpen = false,
}: ThreadEditModalProps) {
  const [seriesTagEditorOpen, setSeriesTagEditorOpen] = useState<boolean>(openSeriesTagsOnOpen)
  const seriesTags = useEffectiveTags('Thread', thread.id)
  const wasEditOpenRef = useRef(isEditOpen)

  // Reset the inline tag editor when Edit Series is actually closed (not on the
  // initial mount while it is still closed) so a reopen starts clean (#8260).
  useEffect(() => {
    if (wasEditOpenRef.current && !isEditOpen) setSeriesTagEditorOpen(false)
    wasEditOpenRef.current = isEditOpen
  }, [isEditOpen])
  return (
    <Modal
      isOpen={isEditOpen}
      title="Edit Series"
      onClose={handleEditClose}
      overlayClassName="edit-modal__overlay"
    >
      <div className="space-y-4">
        <form id="edit-thread-form" className="space-y-4" onSubmit={handleEditSubmit}>
          <div className="space-y-2">
            <label className="text-sm font-medium text-[var(--theme-text-dim)]">
              Title
            </label>
            <input
              value={editForm.title}
              onChange={(event) => setEditForm({ ...editForm, title: event.target.value })}
              className="w-full rounded-xl px-3 py-2 text-sm form-control"
              required
            />
          </div>

          {thread.total_issues === null && (
            <div className="space-y-2">
              <label className="text-sm font-medium text-[var(--theme-text-dim)]">
                Issues Remaining
              </label>
              <input
                type="number"
                min="0"
                value={editForm.issuesRemaining}
                onChange={(event: ChangeEvent<HTMLInputElement>) =>
                  setEditForm({
                    ...editForm,
                    issuesRemaining: Number.parseInt(event.target.value, 10) || 0,
                  })
                }
                className="w-full rounded-xl px-3 py-2 text-sm form-control"
              />
            </div>
          )}

          <div className="space-y-2">
            <label htmlFor={editNotesId} className="text-sm font-medium text-[var(--theme-text-dim)]">
              Notes
            </label>
            <textarea
              id={editNotesId}
              value={editForm.notes}
              onChange={(event) => setEditForm({ ...editForm, notes: event.target.value })}
              className="w-full rounded-xl px-3 py-2 text-sm form-control min-h-[80px]"
            />
          </div>
          <CreatorInput
            creators={editForm.manualCreatorCredits}
            onChange={(next) => setEditForm({ ...editForm, manualCreatorCredits: next })}
          />
        </form>

        {/* Series tags: direct assignments can be created and removed here, in the
            same Edit Series workflow, instead of a separate tag editor (#8260). */}
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-sm font-bold text-[var(--theme-text-muted)]">
              Tags
            </span>
            {!seriesTagEditorOpen && (
              <button
                type="button"
                onClick={() => setSeriesTagEditorOpen(true)}
                aria-label="Edit series tags"
                className="rounded-lg border border-[var(--theme-border)] px-2.5 py-1 text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
              >
                Edit tags
              </button>
            )}
          </div>
          {seriesTagEditorOpen ? (
            <TagEditor
              targetType="Thread"
              targetId={thread.id}
              targetLabel={thread.title}
              isOpen
              onClose={() => setSeriesTagEditorOpen(false)}
              inline
            />
          ) : (
            <TagChips
              data={seriesTags.data}
              isPending={seriesTags.isPending}
              isError={seriesTags.isError}
              label="Tags"
              onRetry={() => void seriesTags.refetch()}
            />
          )}
        </div>

        {thread.total_issues !== null && (
          <IssueToggleList
            ref={issueToggleListRef}
            threadId={thread.id}
            onOpenDependencies={() => setIsDependencyOpen(true)}
            onIssueChanged={() => {
              // Issue mutations can satisfy blockers or change Queue/Thread/Roll/Reading
              // List projections; reconcile all open views without a hard reload (#5537).
              void invalidateAfterIssueEdit(client, thread.id)
            }}
            deferred={true}
            onPendingMutationsChange={setHasPendingIssueEdits}
          />
        )}

        {editError && (
          <p
            role="alert"
            data-testid="thread-edit-error"
            className="rounded-xl border border-[var(--theme-danger)] bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-danger)]"
          >
            {editError}
          </p>
        )}

        <button
          type="submit"
          form="edit-thread-form"
          disabled={updateMutation.isPending}
          className="w-full py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
        >
          {updateMutation.isPending ? 'Saving...' : 'Save Changes'}
        </button>
      </div>
    </Modal>
  )
}
