import { describe, it, expect } from 'vitest'
import { writeRollSnoozes, readRollSnoozes } from '../services/api-roll'

describe('cookie', () => {
  it('persists', () => {
    writeRollSnoozes([99])
    expect(readRollSnoozes()).toEqual([99])
  })
})
