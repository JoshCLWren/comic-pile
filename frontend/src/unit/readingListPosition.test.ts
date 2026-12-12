import { describe, expect, it } from 'vitest'
import type { ReadingListReader } from '../services/api-custom-cbl'
import { positionWaitText } from '../utils/readingListPosition'

type Row = ReadingListReader['entries'][number]

const blocked: Row = {
  id: 10, issue_id: 100, thread_id: 50, position: 1,
  series_name: 'Saga', issue_number: '10', gate: 'none',
  is_checkpoint: false, checkpoint_target_issue_ids: [],
  availability: 'blocked',
  status: 'unread',
  skipped: false,
  explanation: { is_blocked: true, blocking_dependencies: [], blocking_reasons: ['Earlier unread comic', 'Earlier unread comic', 'External milestone'] },
}

describe('saved Reading List waits', () => {
  it('shows canonical blockers once each and does not synthesize requirements', () => {
    expect(positionWaitText(blocked)).toBe('Waiting: Earlier unread comic; External milestone.')
    expect(positionWaitText({ ...blocked, explanation: null })).toBe('Waiting; details unavailable.')
    expect(positionWaitText(undefined)).toBeNull()
  })

  it('does not show live waits for read, skipped or eligible entries', () => {
    expect(positionWaitText({ ...blocked, status: 'read' })).toBeNull()
    expect(positionWaitText({ ...blocked, skipped: true })).toBeNull()
    expect(positionWaitText({ ...blocked, availability: 'available' })).toBeNull()
  })

  it('keeps exclusions, inactivity and the series frontier distinct', () => {
    expect(positionWaitText({ ...blocked, availability: 'excluded' })).toBe('Excluded from your collection.')
    expect(positionWaitText({ ...blocked, availability: 'inactive' })).toBe('Series is inactive.')
    expect(positionWaitText({ ...blocked, availability: 'later' })).toBe('After earlier unread issues in this series.')
  })
})
