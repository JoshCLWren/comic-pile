import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it, vi } from 'vitest'
import { rollEventAdvanced } from '../hooks/rollMutationReconciliation'
import { queryKeys } from '../query/queryKeys'
import { applyRollOfferResponse, refreshRollPoolAfterResult } from '../query/rollOfferCacheEffects'
import type { RollResponse, RollResultView } from '../types'
import { cast } from '../utils/cast'

const view: RollResultView = {
  series_title: 'Saga', issue_number: '5', story_title: 'Chapter Five',
  cover_url: 'https://comicvine.example/covers/saga-5.jpg', cover_date: '2012-08-01',
  credits: [{ name: 'Fiona Staples', role: 'artist' }],
  tags: { characters: ['Alana'], teams: [], other: [] },
  reason: 'Saga is next in your queue.',
}

function offer(fields: Partial<RollResponse> = {}): RollResponse {
  // SAFETY: the cache write reads only the fields set here.
  return cast<RollResponse>({
    thread_id: 44, issue_id: 401, issue_number: '5', die_size: 8, result: 3,
    result_view: view, ...fields,
  })
}

describe('applyRollOfferResponse (#7511)', () => {
  it('writes the die, the roll event, the result view and the cover, and starts no read', () => {
    const client = new QueryClient()
    const invalidate = vi.spyOn(client, 'invalidateQueries')
    client.setQueryData(queryKeys.roll.dieState(), {
      die: 6, ladder: [4, 6, 8], default_die: 4, last_roll: null,
    })
    applyRollOfferResponse(client, offer())
    expect(client.getQueryData(queryKeys.roll.dieState())).toEqual({
      die: 8, ladder: [4, 6, 8], default_die: 4,
      last_roll: { die: 8, issue_id: 401, issue_number: '5', result: 3, rolled_at: null, thread_id: 44 },
    })
    expect(client.getQueryData(queryKeys.roll.resultView(401))).toEqual(view)
    expect(client.getQueryData(queryKeys.covers.issue(401))).toBe(view.cover_url)
    expect(client.getQueryData(queryKeys.roll.committedWriteAt())).toEqual(expect.any(Number))
    expect(invalidate).not.toHaveBeenCalled()
  })

  it('skips the result view when the offer has none', () => {
    const client = new QueryClient()
    applyRollOfferResponse(client, offer({ result_view: null }))
    expect(client.getQueryData(queryKeys.roll.resultView(401))).toBeUndefined()
    expect(client.getQueryData(queryKeys.covers.issue(401))).toBeUndefined()
  })

  it('reads the eligible pool once when asked after the result', () => {
    const client = new QueryClient()
    const invalidate = vi.spyOn(client, 'invalidateQueries')
    refreshRollPoolAfterResult(client)
    expect(invalidate).toHaveBeenCalledTimes(1)
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.roll.eligibleIssueIdsAll() })
  })
})

describe('rollEventAdvanced after an offer seeded the event (#7511)', () => {
  const seeded = { die: 8, issue_id: 401, issue_number: '5', result: 3, rolled_at: null, thread_id: 44 }
  const read = (threadId: number) => ({ ...seeded, thread_id: threadId, rolled_at: '2026-12-20T17:00:00Z' })

  it('treats the same thread as the seeded event', () => {
    expect(rollEventAdvanced(seeded, read(44))).toBe(false)
  })

  it('treats another thread as a new event', () => {
    expect(rollEventAdvanced(seeded, read(45))).toBe(true)
  })

  it('still treats any event as new when nothing was known before', () => {
    expect(rollEventAdvanced(undefined, read(44))).toBe(true)
  })
})
