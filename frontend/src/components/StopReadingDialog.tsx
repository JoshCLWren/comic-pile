import { useRef, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import ConfirmDialog from './ConfirmDialog'
import { threadsApi } from '../services/api-threads'
import { invalidateAfterQueueMembershipChange } from '../query/cacheEffects'
import { getApiErrorDetail } from '../utils/apiError'

interface StopReadingDialogProps {
  isOpen: boolean
  /** Exact owned thread whose publishing series stops. */
  threadId: number
  /** Displayed series title, used to name the action in the confirmation. */
  seriesTitle: string
  onClose: () => void
  /** Fired after a successful stop with the server's affected-scope result. */
  onStopped?: (result: { affectedThreadIds: number[]; abandonedIssueIds: number[] }) => void
}

/**
 * Compact confirmation for stopping one exact publishing series (#6746).
 *
 * Names the selected series, states what stopping does to its unread issues
 * and list entries, and keeps other lists and history by default. Submits
 * exactly once through the canonical transactional stop-reading API; on
 * cancel or failure the reader's drafts and current position are preserved.
 */
export default function StopReadingDialog({
  isOpen,
  threadId,
  seriesTitle,
  onClose,
  onStopped,
}: StopReadingDialogProps) {
  const queryClient = useQueryClient()
  const [error, setError] = useState<string | null>(null)
  const submittingRef = useRef(false)

  const stop = useMutation({
    mutationFn: () =>
      threadsApi.stopReadingSeries({ thread_id: threadId }),
    onSuccess: async (response) => {
      setError(null)
      await invalidateAfterQueueMembershipChange(queryClient, threadId)
      onStopped?.({
        affectedThreadIds: response.affected_thread_ids ?? [],
        abandonedIssueIds: response.abandoned_issue_ids ?? [],
      })
    },
    onError: (reason: unknown) => {
      setError(getApiErrorDetail(reason) || 'Could not stop reading this series.')
    },
    onSettled: () => {
      submittingRef.current = false
    },
  })

  const isPending = stop.isPending
  const confirmLabel = isPending ? 'Stopping…' : `Stop reading “${seriesTitle}”`

  if (!isOpen) return null

  return (
    <ConfirmDialog
      isOpen={isOpen}
      title="Stop reading this series"
      confirmLabel={confirmLabel}
      cancelLabel="Cancel"
      isPending={isPending}
      error={error}
      onConfirm={() => {
        if (submittingRef.current || stop.isPending) return
        submittingRef.current = true
        void stop.mutate(undefined)
      }}
      onCancel={onClose}
      data-testid="stop-reading-series-dialog"
    >
      <div className="space-y-3">
        <p className="text-sm text-[var(--theme-text-primary)]">
          Stopping will drop <strong>{seriesTitle}</strong>'s unread issues from your
          personal reading order and skip its entries in your lists.
        </p>
        <p className="text-sm text-[var(--theme-text-muted)]">
          Your other lists, reading history and ratings are kept. You can resume this
          series later from your excluded series.
        </p>
      </div>
    </ConfirmDialog>
  )
}
