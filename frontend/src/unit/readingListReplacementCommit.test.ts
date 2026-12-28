import { describe, expect, it } from 'vitest'
import {
  buildReplacementCommitPayload,
  describeReplacementError,
  replacementIdempotencyKey,
} from '../utils/readingListReplacementCommit'
import type { CustomCBL } from '../services/api-custom-cbl'
import { existingList as fixtureList } from './fixtures/customCblFixture'
import { serverReplacementPreview } from './fixtures/customCblReplacementSources'

const existingList: CustomCBL = {
  ...fixtureList,
  mode: 'loose',
  entries: fixtureList.entries.map((entry) => ({ ...entry, gate: 'none' })),
}
const intent = {
  selectedIssueIds: [26360, 30002],
  omittedManualIssueIds: [30001],
  confirmManualRemovals: true,
}

function axiosError(code: string) {
  return {
    isAxiosError: true,
    response: { status: 409, data: { detail: { code, message: 'server text' } } },
  }
}

describe('replacement commit payload', () => {
  it('carries source identity, version token, reviewed ids and manual-removal consent', () => {
    const payload = buildReplacementCommitPayload({
      list: existingList,
      preview: serverReplacementPreview,
      sourceListId: 77,
      intent,
      reviewedEntries: [
        { comicId: 26360, title: 'Starman #55', included: true, cblEntryId: 11 },
        { comicId: 30002, title: 'JSA #1', included: true, cblEntryId: 12 },
        { comicId: 30009, title: 'JSA #2', included: false, cblEntryId: 13 },
        { comicId: 30001, title: 'Manual', included: true, manual: true },
      ],
    })
    expect(payload).toMatchObject({
      source_list_id: 77,
      content_hash: serverReplacementPreview.content_hash,
      revision_sha: serverReplacementPreview.revision_sha,
      expected_updated_at: serverReplacementPreview.expected_updated_at,
      issue_ids: [26360, 30002],
      confirm_manual_removals: true,
      entry_decisions: { '11': true, '12': true, '13': false },
    })
    // Only saved entries retain an intent; the new 30002 entry has none.
    expect(Object.keys(payload.entry_intents ?? {})).toEqual(['26360'])
    // Overlap decisions stay unset so the server keeps the list's saved choices.
    expect(payload.overlap_decisions).toBeUndefined()
  })

  it('never sends manual-removal consent that the reader did not give', () => {
    const payload = buildReplacementCommitPayload({
      list: existingList,
      preview: serverReplacementPreview,
      sourceListId: 77,
      intent: { ...intent, confirmManualRemovals: false },
      reviewedEntries: [],
    })
    expect(payload.confirm_manual_removals).toBe(false)
  })
})

describe('replacement idempotency key', () => {
  const key = (overrides = {}, selected = intent) =>
    replacementIdempotencyKey(9, 77, { ...serverReplacementPreview, ...overrides }, selected)

  it('is identical for a retry of the same reviewed commit', () => {
    expect(key()).toBe(key())
  })

  it('changes when the review, version token, source revision or consent changes', () => {
    const base = key()
    expect(key({ expected_updated_at: '2026-09-14T04:00:00Z' })).not.toBe(base)
    expect(key({ revision_sha: 'other' })).not.toBe(base)
    expect(key({}, { ...intent, selectedIssueIds: [26360] })).not.toBe(base)
    expect(key({}, { ...intent, confirmManualRemovals: false })).not.toBe(base)
  })
})

describe('replacement guard messages', () => {
  it.each([
    ['reading_list_replacement_stale', 'changed after you reviewed it'],
    ['cbl_source_revision_stale', 'shared reading list changed'],
    ['manual_entry_removal_requires_confirmation', 'manual comics would be dropped'],
    ['replacement_idempotency_conflict', 'already submitted'],
  ])('explains %s as a no-write rejection', (code, text) => {
    const message = describeReplacementError(axiosError(code), 'fallback')
    expect(message).toContain(text)
    expect(message).toContain('Nothing')
  })

  it('falls back to the server detail, then the supplied default', () => {
    expect(describeReplacementError(axiosError('other_code'), 'fallback')).toBe('server text')
    expect(describeReplacementError({}, 'fallback')).toBe('fallback')
  })
})
