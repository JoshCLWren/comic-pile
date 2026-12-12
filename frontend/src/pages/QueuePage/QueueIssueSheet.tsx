import Modal from '../../components/Modal'
import QueueNextIssueCard from './QueueNextIssueCard'

interface QueueIssueSheetProps {
  isOpen: boolean
  threadId: number
  threadTitle: string
  issuesRemaining?: number | null
  onMigrate?: () => void
  onClose: () => void
  /**
   * Focus target for close. Modal restores it as-is; the page owner points
   * it at the opening row control, or retargets it to the nearest surviving
   * neighbour when a cover repair removed the origin row (#6666).
   */
  returnFocusRef: React.RefObject<HTMLElement | null>
}

/**
 * Narrow-Queue presentation of the exact owned issue (#6643).
 *
 * Reuses the shared #6641 cover-forward detail and direct actions inside the
 * standard phone bottom sheet. The sheet never replaces the cover gallery and
 * adds no route or API: it is an overlay over the same Queue state, so the
 * reader's filter and scroll position survive both the Close control and
 * browser Back.
 */
export default function QueueIssueSheet({
  isOpen,
  threadId,
  threadTitle,
  issuesRemaining,
  onMigrate,
  onClose,
  returnFocusRef,
}: QueueIssueSheetProps) {
  return (
    <Modal
      isOpen={isOpen}
      title="Issue details"
      onClose={onClose}
      data-testid="queue-issue-sheet"
      returnFocusRef={returnFocusRef}
    >
      <QueueNextIssueCard
        threadId={threadId}
        threadTitle={threadTitle}
        issuesRemaining={issuesRemaining}
        onMigrate={onMigrate}
      />
    </Modal>
  )
}
