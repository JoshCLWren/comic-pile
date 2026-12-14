import { useId, useState, type ChangeEvent } from 'react'
import { useUpdateThread } from '../hooks/useThread'
import { getApiErrorDetail } from '../utils/apiError'

/**
 * The reader's own mark that a series has finished publishing (#6795).
 * Roll's Finish Him! face only considers series that carry this mark, so the
 * site never guesses a run has ended from how many issues happen to be tracked.
 */
export function PublishingRunToggle({ threadId, complete }: { threadId: number; complete: boolean }) {
  const checkboxId = useId()
  const helpId = useId()
  const updateMutation = useUpdateThread()
  const [error, setError] = useState<string | null>(null)

  const handleChange = async (event: ChangeEvent<HTMLInputElement>) => {
    setError(null)
    try {
      await updateMutation.mutate({
        id: threadId,
        data: { publishing_run_complete: event.target.checked },
      })
    } catch (err) {
      setError(getApiErrorDetail(err))
    }
  }

  return (
    <div className="surface-panel p-3 md:p-4 space-y-1">
      <div className="flex items-center gap-2">
        <input
          id={checkboxId}
          type="checkbox"
          className="h-4 w-4"
          checked={complete}
          disabled={updateMutation.isPending}
          aria-describedby={helpId}
          onChange={handleChange}
        />
        <label htmlFor={checkboxId} className="text-sm font-bold text-[var(--theme-text-primary)]">
          This series has finished publishing
        </label>
      </div>
      <p id={helpId} className="text-xs text-[var(--theme-text-dim)]">
        Roll can offer Finish Him! for finished series you have started.
      </p>
      {error && (
        <p className="text-xs text-[var(--theme-error)]" role="alert">{error}</p>
      )}
    </div>
  )
}
