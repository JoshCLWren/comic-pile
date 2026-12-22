import { useStopReadingDialog } from '../hooks/useStopReadingDialog'

interface StopReadingSeriesActionProps {
  /** Exact owned thread whose publishing series stops. */
  threadId: number
  /** Displayed series title, used to name the action and its confirmation. */
  seriesTitle: string
  /** Surface-owned button treatment; the shared dialog stays identical. */
  className: string
  onStopped?: () => void
  showSeriesTitle?: boolean
  disabled?: boolean
}

/**
 * The one series-level Stop reading trigger (#6746).
 *
 * Queue series cards, the Roll decision, the Thread header, Reading List
 * entries and the shared issue card render this trigger instead of their own
 * stop/abandon copy, so every surface opens the same compact confirmation and
 * commits through the same canonical transactional API.
 */
export default function StopReadingSeriesAction({
  threadId,
  seriesTitle,
  className,
  disabled = false,
  showSeriesTitle = false,
  onStopped,
}: StopReadingSeriesActionProps) {
  const stopReading = useStopReadingDialog(onStopped)

  return (
    <>
      <button
        type="button"
        onClick={() => stopReading.start(threadId, seriesTitle)}
        disabled={disabled}
        aria-label={`Stop reading ${seriesTitle}`}
        title="Stops this exact publishing series in your personal reading order; other lists, history and ratings are kept."
        className={className}
      >
        {showSeriesTitle ? `Stop reading ${seriesTitle}` : 'Stop reading'}
      </button>
      {stopReading.dialog}
    </>
  )
}
