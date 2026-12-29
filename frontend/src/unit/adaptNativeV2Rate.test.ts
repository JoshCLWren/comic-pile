import { describe, expect, it } from 'vitest'
import { adaptNativeV2Rate } from '../services/adaptNativeV2Rate'
import type { components } from '../generated/openapi'
import { cast } from '../utils/cast'

type IssueReadRateResponse = components['schemas']['IssueReadRateResponse']

describe('adaptNativeV2Rate', () => {
  it('preserves the committed Roll die and exact Undo snapshot', () => {
    // SAFETY: only the progress and identity fields consumed by the adapter are provided.
    const native = cast<IssueReadRateResponse>({
      die_after: 12,
      undo_snapshot_id: 907,
      issue: {
        issue_id: 31,
        issue_number: '5',
        thread_id: 7,
        thread_title: 'Saga',
        read_at: '2026-11-29T02:00:00Z',
      },
      thread: {
        thread_id: 7,
        issues_remaining: 2,
        status: 'active',
        last_rating: 4.5,
        reading_progress: '50%',
        next_unread_issue_id: 32,
      },
      read_event_created: true,
    })

    expect(adaptNativeV2Rate(native)).toMatchObject({ die_after: 12, undo_snapshot_id: 907 })
  })
})
