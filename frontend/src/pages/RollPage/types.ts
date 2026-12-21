import type { Thread, SessionThread, RollResponse } from '../../types'

export type RatingThread = Pick<
  Thread,
  'id' | 'title' | 'issues_remaining' | 'queue_position' | 'total_issues' | 'reading_progress'
> &
  Pick<
    SessionThread,
    | 'issue_id'
    | 'issue_number'
    | 'issue_number_alias'
    | 'provider_issue_number'
    | 'next_issue_id'
    | 'next_issue_number'
    | 'last_rolled_result'
  > & {
    /**
     * Die size the recorded `last_rolled_result` was rolled on, captured from
     * the same offer/selection as the face (#7626). The live die may move while
     * a rating saves; the result line must never mix it with this face.
     */
    last_rolled_die_size?: number | null
    /** Concise, reader-facing reason for this roll selection (null when none) */
    explanation?: string | null
  }

export type ThreadMetadata = Partial<
  RollResponse & SessionThread & { result?: number; last_rolled_die_size?: number | null }
>