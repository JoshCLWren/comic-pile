import { describe, expect, it } from 'vitest'
import {
  adoptionErrorMessage,
  adoptionFailureKind,
  alreadyAdoptedListId,
  isAlreadyAdoptedConflict,
  recoverAmbiguousAdoption,
} from '../utils/cblAdoptionErrors'

function conflict(status: number, detail: unknown): Error {
  return Object.assign(new Error('Conflict'), {
    isAxiosError: true,
    response: { status, data: { detail } },
  })
}

describe('adoption error helpers', () => {
  it('recognizes only the already_adopted conflict code (#6634)', () => {
    expect(
      isAlreadyAdoptedConflict(conflict(409, { code: 'already_adopted', message: 'you have it' })),
    ).toBe(true)
    expect(isAlreadyAdoptedConflict(conflict(409, { code: 'stale_preview', message: 'changed' }))).toBe(
      false,
    )
    expect(isAlreadyAdoptedConflict(conflict(409, 'changed'))).toBe(false)
    expect(isAlreadyAdoptedConflict(conflict(422, { code: 'already_adopted' }))).toBe(false)
    expect(isAlreadyAdoptedConflict(new Error('offline'))).toBe(false)
  })

  it('reads the canonical list ID from an already-adopted conflict (#7110)', () => {
    const withList = (detail: unknown) => conflict(409, detail)
    expect(
      alreadyAdoptedListId(
        withList({ code: 'already_adopted', message: 'you have it', custom_cbl_list_id: 900 }),
      ),
    ).toBe(900)
    expect(
      alreadyAdoptedListId(withList({ code: 'already_adopted', message: 'you have it' })),
    ).toBeNull()
    expect(
      alreadyAdoptedListId(withList({ code: 'stale_preview', custom_cbl_list_id: 900 })),
    ).toBeNull()
    for (const bad of [0, -1, 900.5, '900', null]) {
      expect(
        alreadyAdoptedListId(
          withList({ code: 'already_adopted', message: 'you have it', custom_cbl_list_id: bad }),
        ),
      ).toBeNull()
    }
  })

  it('classifies adoption failures truthfully (#7110)', () => {
    // Lost connections and client timeouts are ambiguous: the write may have
    // committed and only the frozen receipt replay can tell.
    expect(adoptionFailureKind(Object.assign(new Error('Network Error'), { code: 'ERR_NETWORK' }))).toBe(
      'ambiguous',
    )
    expect(
      adoptionFailureKind(Object.assign(new Error('timeout of 10000ms exceeded'), { code: 'ECONNABORTED' })),
    ).toBe('ambiguous')
    // Adoption-scoped ambiguous server errors: the handler's 503 database
    // outage / application timeout, gateway 502/504 responses, and an
    // edge-issued 408 that can arrive after the server committed (#7110).
    for (const status of [408, 502, 503, 504]) {
      expect(adoptionFailureKind(conflict(status, 'temporarily unavailable'))).toBe('ambiguous')
    }
    // Definite answers keep their own kinds — never an ambiguous retry.
    expect(adoptionFailureKind(conflict(409, { code: 'stale_preview', message: 'changed' }))).toBe(
      'stale_preview',
    )
    expect(adoptionFailureKind(conflict(409, { code: 'already_adopted', message: 'you have it' }))).toBe(
      'already_adopted',
    )
    expect(adoptionFailureKind(conflict(422, { code: 'adoption_error', message: 'invalid' }))).toBe(
      'validation',
    )
    expect(adoptionFailureKind(conflict(500, { code: 'adoption_unexpected_error' }))).toBe(
      'confirmed_failure',
    )
    expect(adoptionFailureKind(conflict(404, 'not found'))).toBe('confirmed_failure')
    expect(adoptionFailureKind(new Error('boom'))).toBe('confirmed_failure')
  })

  it('replays an ambiguous attempt exactly once and surfaces definite answers (#7110)', async () => {
    const unavailable = conflict(503, 'temporarily unavailable')
    let calls = 0
    await expect(
      recoverAmbiguousAdoption(async () => {
        calls += 1
        if (calls === 1) throw unavailable
        return 'recovered'
      }),
    ).resolves.toBe('recovered')
    expect(calls).toBe(2)

    calls = 0
    await expect(
      recoverAmbiguousAdoption(async () => {
        calls += 1
        throw unavailable
      }),
    ).rejects.toBe(unavailable)
    expect(calls).toBe(2)

    const definite = conflict(409, { code: 'stale_preview', message: 'changed' })
    calls = 0
    await expect(
      recoverAmbiguousAdoption(async () => {
        calls += 1
        if (calls === 1) throw unavailable
        throw definite
      }),
    ).rejects.toBe(definite)
    expect(calls).toBe(2)

    calls = 0
    await expect(
      recoverAmbiguousAdoption(async () => {
        calls += 1
        throw definite
      }),
    ).rejects.toBe(definite)
    expect(calls).toBe(1)
  })

  it('shows the plain backend message for an already adopted source (#6634)', () => {
    const message = 'You already have this source in a Reading List. Open that list to update it.'
    expect(
      adoptionErrorMessage(
        conflict(409, { code: 'already_adopted', message }),
        'Unable to complete the CBL workflow.',
      ),
    ).toBe(message)
  })
})
