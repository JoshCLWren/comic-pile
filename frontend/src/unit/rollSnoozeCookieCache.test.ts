import { beforeEach, expect, it } from 'vitest'
import { createRollApi, readRollSnoozes } from '../services/api-roll'
import { createHttpClientStub } from './httpClientStub'
import type { RollResponse } from '../types'

const client = createHttpClientStub()

function rollResponse(overrides: Partial<RollResponse> = {}): RollResponse {
  return {
    thread_id: 1,
    title: 'Series',
    issues_remaining: 1,
    queue_position: 1,
    die_size: 6,
    result: 1,
    face_landings: [1],
    resolving_face: 1,
    direct_face: 1,
    offset: 0,
    snoozed_count: 0,
    issue_id: 10,
    issue_number: '1',
    next_issue_id: 10,
    next_issue_number: '1',
    total_issues: 1,
    reading_progress: '0/1',
    explanation: null,
    last_rolled_result: 1,
    snoozed_thread_id: null,
    snoozed_thread_ids: null,
    result_view: null,
    ...overrides,
  }
}

beforeEach(() => {
  globalThis.sessionStorage?.removeItem('comicpile:roll:pending-offer')
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
  client.post.mockReset().mockResolvedValue({})
})

it('replaces the cookie with the server active snooze list (#7907)', async () => {
  // Browser has a stale id (expired/unsnoozed on another device) plus a real one.
  globalThis.document.cookie = `comicpile_roll_snoozes=${encodeURIComponent('[5,9]')}; path=/`
  // Server says only thread 9 is still active (and reports ascending ids).
  client.post.mockResolvedValueOnce(rollResponse({ snoozed_thread_ids: [9] }))

  const api = createRollApi(client)
  await api.roll()

  // Stale id 5 disappears; cookie becomes exactly the server list.
  expect(readRollSnoozes()).toEqual([9])
})

it('keeps the cookie empty when the server list is empty (#7907)', async () => {
  globalThis.document.cookie = `comicpile_roll_snoozes=${encodeURIComponent('[5]')}; path=/`
  client.post.mockResolvedValueOnce(rollResponse({ snoozed_thread_ids: [] }))

  const api = createRollApi(client)
  await api.roll()

  expect(readRollSnoozes()).toEqual([])
})

it('falls back to appending snoozed_thread_id when the field is absent', async () => {
  globalThis.document.cookie = `comicpile_roll_snoozes=${encodeURIComponent('[5]')}; path=/`
  // Older response shape: no snoozed_thread_ids field.
  const legacy = rollResponse({ snoozed_thread_id: 7 })
  // SAFETY: test simulates a pre-#7907 response that omits the new field.
  delete (legacy as { snoozed_thread_ids?: number[] | null }).snoozed_thread_ids
  client.post.mockResolvedValueOnce(legacy)

  const api = createRollApi(client)
  await api.roll()

  expect(readRollSnoozes()).toEqual([5, 7])
})
