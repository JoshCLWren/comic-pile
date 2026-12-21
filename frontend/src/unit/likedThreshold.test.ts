import { describe, expect, it } from 'vitest'
import { queueConsequence } from '../utils/likedThreshold'
import { computePredictedDie } from '../pages/RollPage/utils'

describe('3.5 on either side of the reader’s liked line', () => {
  it.each([
    [3, 'Moves this series to the front of the queue.', 4],
    [4, 'Moves this series beyond the next roll range.', 8],
  ] as const)('uses the saved line %s for both copy and next die', (line, copy, die) => {
    expect(queueConsequence(3.5, line)).toBe(copy)
    expect(computePredictedDie(6, 3.5, line)).toBe(die)
  })
})
