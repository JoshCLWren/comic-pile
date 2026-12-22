import { useState } from 'react'
import StopReadingDialog from '../components/StopReadingDialog'

/**
 * Owns the one Stop Reading target and its compact confirmation so a surface
 * only wires a trigger (#6746).
 */
export function useStopReadingDialog(afterStop?: () => void) {
  const [threadId, setThreadId] = useState<number | null>(null)
  const [seriesTitle, setSeriesTitle] = useState('')

  const start = (nextThreadId: number, nextSeriesTitle: string) => {
    setThreadId(nextThreadId)
    setSeriesTitle(nextSeriesTitle)
  }

  const close = () => {
    setThreadId(null)
    setSeriesTitle('')
  }

  const dialog =
    threadId == null ? null : (
      <StopReadingDialog
        isOpen
        threadId={threadId}
        seriesTitle={seriesTitle}
        onClose={close}
        onStopped={() => { close(); afterStop?.() }}
      />
    )

  return { start, dialog }
}
