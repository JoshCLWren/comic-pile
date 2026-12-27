import { beforeEach, expect, it, vi } from 'vitest'
import { addRollSnooze, createRollApi, readRollSnoozes } from '../services/api-roll'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()

beforeEach(() => {
  globalThis.sessionStorage?.removeItem('comicpile:roll:pending-offer')
  globalThis.document.cookie = 'comicpile_roll_snoozes=; expires=Thu, 01 Jan 1970 00:00:00 GMT'
  client.get.mockReset().mockResolvedValue({ rollable: [], pool_reason: 'no_series' })
  client.post.mockReset().mockResolvedValue({})
})

it('scopes a Queue reroll to the exact pending comic (#4589)', async () => {
  const isolated = createRollApi(client)
  await isolated.reroll(42)

  expect(client.post).toHaveBeenCalledWith(
    '/v2/roll/offer',
    expect.objectContaining({
      expected_pending_thread_id: 42,
      idempotency_key: expect.stringMatching(/^roll-offer-[0-9a-f]{32}$/),
    }),
  )
  expect(client.post).not.toHaveBeenCalledWith('/v1/snooze/', expect.anything())
})

it('tracks and clears native temporary snoozes in the browser cookie', () => {
  const isolated = createRollApi(client)
  globalThis.document.cookie = 'comicpile_roll_snoozes=%5B42%5D; path=/; SameSite=Lax'

  expect(isolated.isTemporarilySnoozed(42)).toBe(true)
  expect(isolated.isTemporarilySnoozed(43)).toBe(false)

  isolated.unsnoozeTemporary(42)

  expect(isolated.isTemporarilySnoozed(42)).toBe(false)
})

it('does not reuse an unanswered Queue offer key for a different pending comic', async () => {
  const previousKey = 'roll-offer-0123456789abcdef0123456789abcdef'
  globalThis.sessionStorage?.setItem(
    'comicpile:roll:pending-offer',
    JSON.stringify({ key: previousKey, expectedPendingThreadId: 42 }),
  )
  client.post.mockRejectedValueOnce(new Error('connection dropped')).mockResolvedValueOnce({})

  const isolated = createRollApi(client)
  await expect(isolated.reroll(42)).rejects.toThrow('connection dropped')
  await isolated.reroll(43)

  expect(client.post).toHaveBeenNthCalledWith(
    2,
    '/v2/roll/offer',
    expect.objectContaining({ expected_pending_thread_id: 43 }),
  )
  expect(client.post).not.toHaveBeenNthCalledWith(
    2,
    '/v2/roll/offer',
    expect.objectContaining({ idempotency_key: previousKey }),
  )
})

it('adds a low-rating snooze while preserving existing temporary snoozes', () => {
  globalThis.document.cookie = 'comicpile_roll_snoozes=%5B42%5D; path=/; SameSite=Lax'

  addRollSnooze(7)

  expect(readRollSnoozes()).toEqual([42, 7])
})

it('expires temporary snoozes at local midnight', () => {
  vi.useFakeTimers()
  vi.setSystemTime(new Date(2026, 10, 29, 23, 59, 50))
  try {
    addRollSnooze(7)
    expect(readRollSnoozes()).toEqual([7])

    vi.advanceTimersByTime(20_000)

    expect(readRollSnoozes()).toEqual([])
  } finally {
    vi.useRealTimers()
  }
})

it('discards a pending offer key whose stored thread intent is malformed', async () => {
  const previousKey = 'roll-offer-0123456789abcdef0123456789abcdef'
  globalThis.sessionStorage?.setItem(
    'comicpile:roll:pending-offer',
    JSON.stringify({ key: previousKey, expectedPendingThreadId: '42' }),
  )

  const isolated = createRollApi(client)
  await isolated.reroll(42)

  expect(client.post).not.toHaveBeenCalledWith(
    '/v2/roll/offer',
    expect.objectContaining({ idempotency_key: previousKey }),
  )
})


it('unsnooze posts the v2 command and clears only the selected snooze cookie id (#4589)', async () => {
  const isolated = createRollApi(client)
  globalThis.document.cookie = `comicpile_roll_snoozes=${encodeURIComponent('[8,9]')}; path=/`

  await isolated.unsnooze(8)

  // The server builds the returned pool from this list (#7513).
  expect(client.post).toHaveBeenCalledWith(
    '/v2/roll/unsnooze',
    { thread_id: 8 },
    expect.objectContaining({ params: { snoozed: '8,9' } }),
  )
  expect(readRollSnoozes()).toEqual([9])
})

it('unsnooze sends no snooze list when the browser has none (#7513)', async () => {
  const isolated = createRollApi(client)
  globalThis.document.cookie = `comicpile_roll_snoozes=${encodeURIComponent('[]')}; path=/`

  await isolated.unsnooze(8)

  expect(client.post).toHaveBeenCalledWith('/v2/roll/unsnooze', { thread_id: 8 })
})

it('unsnooze keeps the snooze cookie when the server write fails (#4589)', async () => {
  const isolated = createRollApi(client)
  globalThis.document.cookie = `comicpile_roll_snoozes=${encodeURIComponent('[8,9]')}; path=/`
  client.post.mockRejectedValueOnce(new Error('connection dropped'))

  await expect(isolated.unsnooze(8)).rejects.toThrow('connection dropped')

  expect(readRollSnoozes()).toEqual([8, 9])
})
