import { describe, expect, it } from 'vitest'
import { adaptRollV2Bootstrap } from '../services/adaptRollV2Bootstrap'
import type { RollV2BootstrapResponse } from '../types/rollV2'

// SAFETY: The adapter accesses only the populated fields in this partial
// fixture; omitted fields are not involved in the assertions below.
const sample = {
  session_id: 17,
  user_id: 1,
  pool_reason: 'ready',
  rollable: [{
    thread: {
      id: 101, title: 'Tagged comic',       tags: [{
        id: 1, name: 'Favorites', normalized_name: 'favorites',
        scope: 'global', owner_user_id: null, color: '#336699',
        created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-01T00:00:00Z',
      }],
    },
    issue: { id: 404, number: '12' },
    routes: [{ kind: 'group', name: 'Reading list' }],
    overflow_routes_count: 2,
  }],
// SAFETY: This intentionally partial v2 fixture covers only the adapter's
// relevant runtime invariants; unused session fields are never inspected.
} as RollV2BootstrapResponse

describe('native v2 Roll bootstrap compatibility', () => {
  it('retains die-face tags, exact issue and route labels without diagnostic reports', () => {
    const state = adaptRollV2Bootstrap(sample)
    expect(state.roll_pool[0].tags?.map(tag => tag.name)).toEqual(['Favorites'])
    expect(state.roll_pool[0].issue_id).toBe(404)
    expect(state.roll_pool[0].issue_number).toBe('12')
    expect(state.roll_pool[0].route_labels).toEqual(['Reading list'])
    expect(state.roll_pool[0].overflow_routes_count).toBe(2)
    for (const diagnostic of ['blocked_count', 'stale_thread_count', 'inactive_count', 'excluded_count']) {
      expect(state).not.toHaveProperty(diagnostic)
    }
    expect(state.pool_reason).toBe('ready')
  })

  it('accepts the all_filtered empty-pool reason for the persistent tag constraint (#5962)', () => {
    const filtered = adaptRollV2Bootstrap({ ...sample, pool_reason: 'all_filtered' })
    expect(filtered.pool_reason).toBe('all_filtered')
  })


  it('fails closed when the native response omits rollable candidates', () => {
    const { rollable: _ignored, ...incomplete } = sample
    // SAFETY: deliberately incomplete fixture exercises the adapter's runtime guard.
    expect(() => adaptRollV2Bootstrap(incomplete as RollV2BootstrapResponse))
      .toThrow('Incomplete native Roll v2 bootstrap response')
  })

  it('fails closed when the native response omits or invents an empty-pool reason', () => {
    const { pool_reason: _ignored, ...withoutReason } = sample
    // SAFETY: deliberately incomplete fixture exercises the adapter's runtime guard.
    expect(() => adaptRollV2Bootstrap(withoutReason as RollV2BootstrapResponse))
      .toThrow('Incomplete native Roll v2 bootstrap response')
    const malformed = { ...sample, pool_reason: 'mystery' }
    // SAFETY: deliberately malformed fixture exercises the reason allow-list.
    expect(() => adaptRollV2Bootstrap(malformed as RollV2BootstrapResponse))
      .toThrow('Incomplete native Roll v2 bootstrap response')
  })

  it('refuses native candidate rows with a negative or missing route overflow count', () => {
    const negative = {
      ...sample,
      rollable: [{ ...sample.rollable[0], overflow_routes_count: -1 }],
    }
    // SAFETY: This deliberately malformed candidate must fail at the adapter boundary.
    expect(() => adaptRollV2Bootstrap(negative as RollV2BootstrapResponse))
      .toThrow('Incomplete native Roll v2 candidate')
    const { overflow_routes_count: _ignored, ...missing } = sample.rollable[0]
    const withoutOverflow = { ...sample, rollable: [missing] }
    // SAFETY: This deliberately incomplete candidate must fail at the adapter boundary.
    expect(() => adaptRollV2Bootstrap(withoutOverflow as RollV2BootstrapResponse))
      .toThrow('Incomplete native Roll v2 candidate')
  })

  it('refuses native candidate rows without visible tags', () => {
    const withoutTags = {
      ...sample,
      rollable: [{ ...sample.rollable[0], thread: { id: 101, title: 'No tags' } }],
    }
    // SAFETY: This deliberately malformed candidate must fail at the adapter boundary.
    expect(() => adaptRollV2Bootstrap(withoutTags as RollV2BootstrapResponse))
      .toThrow('Incomplete native Roll v2 candidate')
  })

  it('passes the pending issue alias and provider number into Roll state (#4652)', () => {
    // SAFETY: This intentionally shaped v2 fixture covers only the active-thread alias fields.
    const state = adaptRollV2Bootstrap({
      ...sample,
      active_thread: {
        id: 101,
        title: 'Saga',
        issues_remaining: 5,
        queue_position: 1,
        issues_read: 2,
        tags: [],
        issue_id: 404,
        issue_number: '3',
        issue_number_alias: '100',
        provider_issue_number: '101',
        next_issue_id: 404,
        next_issue_number: '3',
      },
    } as RollV2BootstrapResponse)
    expect(state.active_thread).toMatchObject({
      issue_number: '3',
      issue_number_alias: '100',
      provider_issue_number: '101',
    })
  })
})
