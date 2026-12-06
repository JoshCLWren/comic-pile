import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import { applyUndoneRollRating } from '../query/rollUndoEffects'
import { queryKeys } from '../query/queryKeys'
import type { RollBootstrapResponse } from '../types/rollBootstrap'

function bootstrapWith(overrides: Partial<RollBootstrapResponse>): RollBootstrapResponse {
  // SAFETY: the literal supplies every required bootstrap field; the spread only narrows them
  return {
    session_id: 1,
    user_id: 1,
    pending_thread_id: null,
    last_rolled_result: null,
    session_mode: null,
    active_thread: null,
    roll_pool: [],
    snoozed_threads: [],
    snoozed_count: 0,
    last_read: {
      issue_id: 168,
      issue_number: '168',
      read_at: '2026-12-01T09:28:00Z',
      thread_id: 42,
      thread_title: 'Daredevil',
    },
    ...overrides,
  } as RollBootstrapResponse
}

describe('applyUndoneRollRating (#6026)', () => {
  it('drops the undone series, keeps sibling snoozes, and recomputes the count', () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.roll.bootstrap(), bootstrapWith({
      snoozed_threads: [
        { id: 42, title: 'Daredevil' },
        { id: 99, title: 'Saga' },
      ],
      snoozed_count: 2,
      snoozed_thread_ids: [42, 99],
    }))

    applyUndoneRollRating(client, 42)

    expect(client.getQueryData<RollBootstrapResponse>(queryKeys.roll.bootstrap())).toMatchObject({
      snoozed_threads: [{ id: 99, title: 'Saga' }],
      snoozed_thread_ids: [99],
      snoozed_count: 1,
      last_read: null,
    })
  })

  it('decrements the count for a legacy response without the complete id list', () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.roll.bootstrap(), bootstrapWith({
      snoozed_threads: [{ id: 42, title: 'Daredevil' }],
      snoozed_count: 1,
    }))

    applyUndoneRollRating(client, 42)

    const data = client.getQueryData<RollBootstrapResponse>(queryKeys.roll.bootstrap())
    expect(data).toMatchObject({ snoozed_threads: [], snoozed_count: 0, last_read: null })
    expect(data?.snoozed_thread_ids).toBeUndefined()
  })

  it('still clears Last read when the undone series was not snoozed', () => {
    const client = new QueryClient()
    client.setQueryData(queryKeys.roll.bootstrap(), bootstrapWith({
      snoozed_threads: [{ id: 99, title: 'Saga' }],
      snoozed_count: 1,
      snoozed_thread_ids: [99],
    }))

    applyUndoneRollRating(client, 42)

    expect(client.getQueryData<RollBootstrapResponse>(queryKeys.roll.bootstrap())).toMatchObject({
      snoozed_threads: [{ id: 99, title: 'Saga' }],
      snoozed_thread_ids: [99],
      snoozed_count: 1,
      last_read: null,
    })
  })
})
