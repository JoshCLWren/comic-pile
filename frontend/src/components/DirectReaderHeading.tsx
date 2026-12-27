import type { ReactNode } from 'react'
import StopReadingSeriesAction from './StopReadingSeriesAction'

interface ReaderHeadingProps {
  threadId: number
  seriesTitle: string
  issueTitle: string
  issueNumber: string
  busy: boolean
  onBack: () => void
  children: ReactNode
}

export function DirectReaderHeading({
  threadId, seriesTitle, issueTitle, issueNumber, busy, onBack, children,
}: ReaderHeadingProps) {
  return (
    <header>
      <h2 className="text-xl font-black">{issueTitle}{issueNumber ? ` #${issueNumber}` : ''}</h2>
      <p className="text-sm text-[var(--theme-text-muted)]">Rate it when you finish. Nothing is saved until you save.</p>
      {children}
      <div className="flex flex-wrap gap-3">
        <button type="button" onClick={onBack} disabled={busy} className="min-h-11 px-3 font-bold">Back</button>
        <StopReadingSeriesAction
          threadId={threadId} seriesTitle={seriesTitle} showSeriesTitle onStopped={onBack} disabled={busy}
          className="min-h-11 px-3 font-bold text-[var(--theme-danger)]"
        />
      </div>
    </header>
  )
}

export function ReaderPickerLink({ targetId, open, disabled, onToggle }: {
  targetId: string; open: boolean; disabled: boolean; onToggle: () => void
}) {
  return (
    <a
      href={`#${targetId}`}
      aria-controls={targetId}
      aria-expanded={open}
      aria-disabled={disabled}
      onClick={(event) => {
        event.preventDefault()
        if (!disabled) onToggle()
      }}
      className="inline-flex min-h-11 items-center text-sm font-bold text-[var(--theme-primary-action)] underline"
    >
      {open ? 'Hide issue picker' : 'Choose another owned issue'}
    </a>
  )
}
