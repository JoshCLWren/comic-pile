import { describe, expect, it } from 'vitest'
import {
  adoptionErrorMessage,
  isAlreadyAdoptedConflict,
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
