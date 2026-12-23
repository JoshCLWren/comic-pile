import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useToast } from '../contexts/useToast'
import { invalidateAfterQueueMembershipChange } from '../query/cacheEffects'
import { threadsApi } from '../services/api-threads'
import { getApiErrorDetail } from '../utils/apiError'

interface ResumeReadingSeriesActionProps {
  /** Exact owned thread whose publishing series resumes. */
  threadId: number
  /** Displayed series title, used to name the action and its toast. */
  seriesTitle: string
  /** Surface-owned button treatment; the shared action stays identical. */
  className: string
  disabled?: boolean
}

/**
 * The one series-level Resume reading trigger (#7726).
 *
 * Stopped series use the canonical resume endpoint, which restores the series
 * to the front of the Queue and clears stop-created exclusions. The action
 * reports the result as a toast and refreshes Queue, Roll and Thread views.
 */
export default function ResumeReadingSeriesAction({
  threadId,
  seriesTitle,
  className,
  disabled = false,
}: ResumeReadingSeriesActionProps) {
  const queryClient = useQueryClient()
  const { showToast } = useToast()

  const resume = useMutation({
    mutationFn: () => threadsApi.resumeReadingSeries({ thread_id: threadId }),
    onSuccess: async () => {
      await invalidateAfterQueueMembershipChange(queryClient, threadId)
      showToast(`Resumed "${seriesTitle}" at the top of the queue.`, 'success')
    },
    onError: (reason: unknown) => {
      showToast(
        `Could not resume "${seriesTitle}": ${getApiErrorDetail(reason) || 'Please try again.'}`,
        'error',
      )
    },
  })

  return (
    <button
      type="button"
      onClick={() => resume.mutate()}
      disabled={disabled || resume.isPending}
      aria-label={`Resume reading ${seriesTitle}`}
      title="Restores this series to the top of your queue."
      className={className}
    >
      {resume.isPending ? 'Resuming…' : 'Resume reading'}
    </button>
  )
}
