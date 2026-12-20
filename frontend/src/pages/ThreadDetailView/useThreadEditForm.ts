import { useEffect, useRef, useState, type FormEvent, type RefObject } from 'react'
import type { QueryClient } from '@tanstack/react-query'
import type { useUpdateThread } from '../../hooks/useThread'
import type { useThreadIssuePages } from '../../hooks/useThreadIssues'
import { applyEditedThreadToQueuePages } from '../../query/cacheEffects'
import { getManualCreatorCreditList } from '../../types'
import type { Thread } from '../../types'
import { getApiErrorDetail } from '../../utils/apiError'
import type { IssueToggleListHandle } from '../QueuePage/IssueToggleList'
import { DEFAULT_CREATE_STATE, type EditThreadData, type QueueFormState } from '../QueuePage/types'

// Part of ThreadDetailView, split out for #7427. The page calls this hook at
// the place the edit effects had in the page, so the effect order is the same.

interface ThreadEditFormInput {
  thread: Thread | null | undefined
  locationState: { openEditModal?: boolean } | null | undefined
  updateMutation: ReturnType<typeof useUpdateThread>
  client: QueryClient
  issueToggleListRef: RefObject<IssueToggleListHandle | null>
  issuesLoaded: boolean
  issuesQuery: ReturnType<typeof useThreadIssuePages>
}

/** The Edit Series dialog state: open, draft, save, and the discard prompt. */
export function useThreadEditForm({
  thread, locationState, updateMutation, client, issueToggleListRef, issuesLoaded, issuesQuery,
}: ThreadEditFormInput) {
  const editAutoOpenRef = useRef(false)
  const [isEditOpen, setIsEditOpen] = useState(false)
  const [editForm, setEditForm] = useState<QueueFormState>(DEFAULT_CREATE_STATE)
  const [editError, setEditError] = useState<string | null>(null)
  // MQA-QUEUE-008 / #4356: closing a dirty Edit Series draft via the dialog
  // close control (×, Escape, backdrop) asks whether to discard, mirroring the
  // queue page's Edit Series dialog. Queued deferred issue edits count as
  // unsaved changes until Save flushes them.
  const [showDiscardPrompt, setShowDiscardPrompt] = useState(false)
  const [hasPendingIssueEdits, setHasPendingIssueEdits] = useState(false)

  useEffect(() => {
    if (locationState?.openEditModal !== true || editAutoOpenRef.current || !thread) return
    editAutoOpenRef.current = true
    setEditForm({
      title: thread.title,
      issuesRemaining: thread.issues_remaining,
      notes: thread.notes || '',
      issues: '',
      lastIssueRead: 0,
      onSaleDate: '',
      manualCreatorCredits: getManualCreatorCreditList(thread),
    })
    setIsEditOpen(true)
  }, [locationState, thread])

  const handleEditSubmit = async (event: FormEvent) => {
    event.preventDefault()
    const currentThread = thread!
    setEditError(null)

    try {
      // First, flush any pending issue mutations (add, delete, reorder)
      if (issueToggleListRef.current && issueToggleListRef.current.hasPendingMutations()) {
        await issueToggleListRef.current.flush()
      }

      const updateData: EditThreadData = {
        title: editForm.title,
        // Send the field verbatim so an emptied Notes field is sent as an
        // explicit clear. Only omitting `notes` leaves the saved value
        // unchanged (issue #3629).
        notes: editForm.notes,
        manual_creator_credits: editForm.manualCreatorCredits,
        // A stale snapshot must not overwrite a concurrent edit. The v2 PATCH
        // compares these values under the row lock and returns 409 on mismatch.
        expected: {
          title: currentThread.title,
          notes: currentThread.notes ?? null,
          manual_creator_credits: getManualCreatorCreditList(currentThread),
        },
      }

      if (currentThread.total_issues === null) {
        updateData.issues_remaining = Number(editForm.issuesRemaining)
      }

      const updatedThread = await updateMutation.mutate({
        id: currentThread.id,
        data: updateData,
      })

      applyEditedThreadToQueuePages(client, updatedThread)
      // Keep the editor mounted while its Undo affordance is live. Closing the
      // dialog here would unmount IssueToggleList and the undo bar with it,
      // leaving the reader no way to reverse the just-committed edit (#4654).
      if (!issueToggleListRef.current?.hasUndoPoint()) {
        setIsEditOpen(false)
      }

      if (updatedThread.total_issues !== null && issuesLoaded) {
        await issuesQuery.refetch()
      }
    } catch (error) {
      console.error('Failed to update thread or flush issues:', error)
      setEditError(`Failed to save series: ${getApiErrorDetail(error)}`)
    }
  }

  const openEditModal = () => {
    const currentThread = thread!

    setEditError(null)
    setEditForm({
      title: currentThread.title,
      issuesRemaining: currentThread.issues_remaining,
      notes: currentThread.notes || '',
      issues: '',
      lastIssueRead: 0,
      onSaleDate: '',
      manualCreatorCredits: getManualCreatorCreditList(currentThread),
    })
    setIsEditOpen(true)
  }

  // Dirty check mirrors the queue page's Edit Series dialog (QueueModals):
  // any edited draft field or queued deferred issue edit must prompt before
  // the close control discards it.
  //
  // #5952: for a migrated thread (`total_issues !== null`) the issue count is
  // server-derived from the issue rows, not an editable draft field. A
  // completed toggle changes `thread.issues_remaining` on refetch while the
  // draft still holds the value captured when the dialog opened, so comparing
  // it would leave an already-saved, clean draft looking dirty. Only compare
  // the field when it is actually rendered (unmigrated threads); queued issue
  // edits are tracked separately by `hasPendingIssueEdits`.
  const initialCredits = thread ? getManualCreatorCreditList(thread) : []
  const editFormIsDirty =
    thread != null &&
    (editForm.title !== thread.title ||
      editForm.notes !== (thread.notes ?? '') ||
      (thread.total_issues === null && editForm.issuesRemaining !== thread.issues_remaining) ||
      JSON.stringify(editForm.manualCreatorCredits) !== JSON.stringify(initialCredits))
  const editHasUnsavedChanges = editFormIsDirty || hasPendingIssueEdits

  const handleEditClose = () => {
    if (editHasUnsavedChanges) {
      setShowDiscardPrompt(true)
      return
    }
    setIsEditOpen(false)
  }

  useEffect(() => {
    if (!isEditOpen) {
      setHasPendingIssueEdits(false)
      setShowDiscardPrompt(false)
      setEditError(null)
    }
  }, [isEditOpen])

  return {
    isEditOpen,
    setIsEditOpen,
    editForm,
    setEditForm,
    editError,
    showDiscardPrompt,
    setShowDiscardPrompt,
    setHasPendingIssueEdits,
    handleEditSubmit,
    openEditModal,
    handleEditClose,
  }
}
