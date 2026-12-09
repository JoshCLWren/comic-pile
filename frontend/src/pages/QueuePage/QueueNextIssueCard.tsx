import { DirectReadIssuePanel } from '../../components/DirectReadIssuePanel'

interface Props {
  threadId: number
  threadTitle: string
  issuesRemaining?: number | null
  onMigrate?: () => void
  /** Clears the browser-owned pending selection when the reader rates the
   *  exact pending issue (#6493/#6494). */
  onSaved?: (issueId: number) => void
}

/**
 * Queue's exact owned issue editor. The same read-only lookup and direct
 * Rust issue command power every manual reading surface, including Roll.
 */
export default function QueueNextIssueCard({ threadId, threadTitle, issuesRemaining, onMigrate, onSaved }: Props) {
  return <DirectReadIssuePanel threadId={threadId} threadTitle={threadTitle} issuesRemaining={issuesRemaining} onMigrate={onMigrate} onSaved={onSaved} />
}
