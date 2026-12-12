import Modal from '../../components/Modal'
import QueueNextIssueCard from './QueueNextIssueCard'

interface QueueIssueSheetProps {
  isOpen: boolean
  threadId: number
  threadTitle: string
  issuesRemaining?: number | null
  onMigrate?: () => void
  onClose: () => void
  /** The row control that opened the sheet; Modal restores focus here. */
  returnFocusRef: React.RefObject<HTMLElement | null>
  /**
   * `sheet` is the #6643 phone bottom sheet; `drawer` docks the same exact-issue
   * detail to the right edge at the existing desktop breakpoint (#6665).
   */
  presentation?: 'sheet' | 'drawer'
}

/**
 * Narrow-Queue presentation of the exact owned issue (#6643).
 *
 * Reuses the shared #6641 cover-forward detail and direct actions inside the
 * standard phone bottom sheet. The sheet never replaces the cover gallery and
 * adds no route or API: it is an overlay over the same Queue state, so the
 * reader's filter and scroll position survive both the Close control and
 * browser Back.
 *
 * At the existing desktop breakpoint the same state, exact thread ID, close
 * handler and focus return render as a right-side drawer (#6665) instead of a
 * second detail implementation.
 */
export default function QueueIssueSheet({
  isOpen,
  threadId,
  threadTitle,
  issuesRemaining,
  onMigrate,
  onClose,
  returnFocusRef,
  presentation = 'sheet',
}: QueueIssueSheetProps) {
  return (
    <Modal
      isOpen={isOpen}
      title="Issue details"
      onClose={onClose}
      data-testid="queue-issue-sheet"
      returnFocusRef={returnFocusRef}
      presentation={presentation === 'drawer' ? 'drawer' : 'dialog'}
    >
      <div id={`queue-issue-sheet-${threadId}`}>
        <QueueNextIssueCard
          threadId={threadId}
          threadTitle={threadTitle}
          issuesRemaining={issuesRemaining}
          onMigrate={onMigrate}
          seriesNavigation
        />
      </div>
    </Modal>
  )
}
