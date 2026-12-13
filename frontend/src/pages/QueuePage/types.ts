import type { Issue, ThreadPatchPayload } from '../../types'

export interface ManualCreatorCredit {
  name: string
  roles: string[]
}

export type IssueMutation =
  | { id: number; type: 'reorder'; issueIds: number[] }
  | { id: number; type: 'toggle'; issueId: number; nextStatus: Issue['status'] }
  | {
      id: number
      type: 'create'
      issueRange: string
      strategy?: 'safe_default' | 'numeric_resort'
      expectedIssueIds?: number[]
      acceptedAliasNumbers?: string[]
      /** Exact `YYYY-MM-DD` day for a single-issue create (#6658). */
      onSaleDate?: string
    }

export type QueuedIssueMutation =
  | { type: 'reorder'; issueIds: number[] }
  | { type: 'toggle'; issueId: number; nextStatus: Issue['status'] }
  | {
      type: 'create'
      issueRange: string
      strategy?: 'safe_default' | 'numeric_resort'
      expectedIssueIds?: number[]
      acceptedAliasNumbers?: string[]
      /** Exact `YYYY-MM-DD` day for a single-issue create (#6658). */
      onSaleDate?: string
    }

export type QueueFormState = {
  title: string
  issuesRemaining: number
  notes: string
  issues: string
  lastIssueRead: number
  /** Exact `YYYY-MM-DD` on-sale day for a single manually added issue (#6658). */
  onSaleDate: string
  manualCreatorCredits: ManualCreatorCredit[]
}

/** Body of an edit mutation derived from the queue form state. */
export interface EditThreadData {
  title: string
  /**
   * Notes as typed by the reader. Always sent, including an empty string when
   * the field was cleared, so clearing a note persists (issue #3629). The API
   * treats an omitted field as "leave unchanged".
   */
  notes: string
  issues_remaining?: number
  manual_creator_credits?: ManualCreatorCredit[]
  /** Snapshot of the values the reader saw, used to reject stale edits (409). */
  expected?: ThreadPatchPayload['expected']
}

export const DEFAULT_CREATE_STATE: QueueFormState = {
  title: '',
  issuesRemaining: 1,
  notes: '',
  issues: '',
  lastIssueRead: 0,
  onSaleDate: '',
  manualCreatorCredits: [],
}
