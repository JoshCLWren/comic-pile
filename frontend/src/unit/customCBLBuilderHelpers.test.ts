import { describe, expect, it } from 'vitest'
import { findMatchedEntries, messageFor, sameEntries } from '../components/customCBLBuilderHelpers'
import type { CustomCBLEntry } from '../services/api-custom-cbl'

function entry(overrides: Partial<CustomCBLEntry>): CustomCBLEntry {
  return {
    id: 1, position: 0, issue_id: 1, thread_id: 1, series_name: 'Exiles',
    issue_number: '53', status: 'unread', is_checkpoint: false,
    checkpoint_target_issue_ids: [], gate: 'none', skipped: false,
    ...overrides,
  }
}

describe('customCBLBuilderHelpers', () => {
  it('keeps the space in a title + number search and matches Exiles #53', () => {
    const entries = [
      entry({ issue_id: 99110 }),
      entry({ issue_id: 99111, issue_number: '54' }),
      entry({ issue_id: 99112, series_name: 'Saga', issue_number: '53' }),
    ]
    expect(findMatchedEntries(entries, 'Exiles 53').map(({ entry: match }) => match.issue_id)).toEqual([99110])
    // '#' is the same separator, and a two-word series title still matches.
    expect(findMatchedEntries(entries, 'Exiles #53').map(({ entry: match }) => match.issue_id)).toEqual([99110])
    expect(findMatchedEntries(entries, 'Saga 53').map(({ entry: match }) => match.issue_id)).toEqual([99112])
  })

  it('sameEntries returns false when skipped differs', () => {
    // SAFETY: Empty array is a valid number[] for the checkpoint_target_issue_ids field
    const left = [{ id: 1, position: 0, issue_id: 1, thread_id: 1, series_name: 'S', issue_number: '1', status: 'unread' as const, is_checkpoint: false,
      checkpoint_target_issue_ids: [] as number[], gate: 'none' as const, skipped: false }]
    // SAFETY: Empty array is a valid number[] for the checkpoint_target_issue_ids field
    const right = [{ id: 1, position: 0, issue_id: 1, thread_id: 1, series_name: 'S', issue_number: '1', status: 'unread' as const, is_checkpoint: false,
      checkpoint_target_issue_ids: [] as number[], gate: 'none' as const, skipped: true }]
    expect(sameEntries(left, right)).toBe(false)
  })

  it('messageFor prefers decoded detail message', () => {
    const error = { isAxiosError: true, response: { data: { detail: { message: 'Stale write' } } } }
    expect(messageFor(error, 'fallback')).toBe('Stale write')
  })

  it('messageFor falls back to Error.message then fallback', () => {
    expect(messageFor(new Error('boom'), 'fallback')).toBe('boom')
    expect(messageFor({}, 'fallback')).toBe('fallback')
  })
})
