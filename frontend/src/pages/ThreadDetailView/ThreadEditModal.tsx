import { useEffect, useRef, type ChangeEvent, type FormEvent, type RefObject } from 'react'
import type { QueryClient } from '@tanstack/react-query'
import Modal from '../../components/Modal'
import { TagEditor } from '../../components/Tags/TagEditor'
import { invalidateAfterIssueEdit } from '../../query/cacheEffects'
import type { Thread } from '../../types'
import { IssueToggleList, type IssueToggleListHandle } from '../QueuePage/IssueToggleList'
import { CreatorInput } from '../QueuePage/QueueModals'
import type { QueueFormState } from '../QueuePage/types'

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
  focusSection?: 'tags' | null
}

/** The Edit Series dialog: title, issues remaining, notes, creators, and issues. */
export function ThreadEditModal({
  thread, client, isEditOpen, editForm, setEditForm, editError, editNotesId, issueToggleListRef,
  updateMutation, handleEditClose, handleEditSubmit, setIsDependencyOpen, setHasPendingIssueEdits,
  focusSection = null,
}: ThreadEditModalProps) {
  const tagsSectionRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    if (!isEditOpen || focusSection !== 'tags') return
    tagsSectionRef.current?.scrollIntoView({ block: 'start' })
    const heading = tagsSectionRef.current?.querySelector<HTMLElement>('h3, h2, button, input')
    heading?.focus?.()
  }, [isEditOpen, focusSection])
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

        <div ref={tagsSectionRef} className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3">
          <div className="space-y-1">
            <h3 className="text-sm font-medium text-[var(--theme-text-dim)]">Tags</h3>
            <p className="text-xs text-[var(--theme-text-muted)]">
              Tag changes save immediately. Cancel discards only unsaved series field changes.
            </p>
          </div>
          <TagEditor
            targetType="Thread"
            targetId={thread.id}
            targetLabel={thread.title}
            isOpen={isEditOpen}
            onClose={handleEditClose}
            variant="inline"
          />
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
