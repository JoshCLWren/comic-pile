import { describe, expect, it } from 'vitest'
import {
  queueDisplayOrder,
  resolveQueueMove,
  type QueuePositionEntry,
} from '../utils/queuePosition'

function entry(id: number, queue_position = id, is_blocked = false): QueuePositionEntry {
  return { id, queue_position, is_blocked }
}

function five(): QueuePositionEntry[] {
  return [1, 2, 3, 4, 5].map((id) => entry(id))
}

function ids(entries: QueuePositionEntry[]): number[] {
  return entries.map((item) => item.id)
}

describe('resolveQueueMove', () => {
  it('moves down exactly one place: item 3 of 5 goes to position 4', () => {
    const move = resolveQueueMove(five(), 3, 3)
    expect(move.currentIndex).toBe(2)
    expect(move.destinationIndex).toBe(3)
    expect(move.targetPosition).toBe(4)
    expect(ids(move.order)).toEqual([1, 2, 4, 3, 5])
    expect(move.offset).toBe(-1)
  })

  it('moves up exactly one place: item 3 of 5 goes to position 2', () => {
    const move = resolveQueueMove(five(), 3, 1)
    expect(move.targetPosition).toBe(2)
    expect(ids(move.order)).toEqual([1, 3, 2, 4, 5])
    expect(move.offset).toBe(1)
  })

  it('moves down several places', () => {
    const move = resolveQueueMove(five(), 2, 4)
    expect(move.targetPosition).toBe(5)
    expect(ids(move.order)).toEqual([1, 3, 4, 5, 2])
  })

  it('moves up several places', () => {
    const move = resolveQueueMove(five(), 4, 0)
    expect(move.targetPosition).toBe(1)
    expect(ids(move.order)).toEqual([4, 1, 2, 3, 5])
  })

  it('clamps to the front and back edges', () => {
    expect(resolveQueueMove(five(), 3, -9).targetPosition).toBe(1)
    expect(resolveQueueMove(five(), 3, 99).targetPosition).toBe(5)
    expect(resolveQueueMove(five(), 1, -1).order.map((item) => item.id)).toEqual([1, 2, 3, 4, 5])
  })

  it('requests no change while the slider has not moved', () => {
    const move = resolveQueueMove(five(), 4, null)
    expect(move.currentIndex).toBe(3)
    expect(move.destinationIndex).toBe(3)
    expect(move.targetPosition).toBe(4)
    expect(move.offset).toBe(0)
    expect(ids(move.order)).toEqual([1, 2, 3, 4, 5])
  })

  it('uses the stored position only when the entry is outside the loaded list', () => {
    const move = resolveQueueMove([entry(1), entry(2)], 9, null, { fallbackPosition: 2 })
    expect(move.currentIndex).toBe(1)
    expect(move.targetPosition).toBe(2)

    const outside = resolveQueueMove([entry(1), entry(2)], 9, null, { fallbackPosition: 9 })
    expect(outside.currentIndex).toBe(-1)
    expect(outside.targetPosition).toBe(1)
  })

  it('keeps the stored queue_position out of the index basis when blocked rows sort last', () => {
    // Stored order is a(1), b(2 blocked), c(3); display order is a, c, b.
    const entries = [entry(1), entry(2, 2, true), entry(3)]
    expect(ids(queueDisplayOrder(entries))).toEqual([1, 3, 2])

    // c is displayed second even though its stored position is 3.
    const move = resolveQueueMove(entries, 3, null)
    expect(move.currentIndex).toBe(1)
    expect(move.targetPosition).toBe(2)
  })

  it('clamps a readable move before the blocked group like the server does', () => {
    const entries = [entry(1), entry(2, 2, true), entry(3)]
    const move = resolveQueueMove(entries, 1, 2)
    expect(move.destinationIndex).toBe(1)
    expect(move.targetPosition).toBe(2)
    expect(ids(move.order)).toEqual([3, 1, 2])
  })

  it('preview == commit: the moved row sits at targetPosition - 1 for every direction and distance', () => {
    const entries = five()
    for (const movedId of [1, 3, 5]) {
      for (let requested = 0; requested <= entries.length; requested += 1) {
        const move = resolveQueueMove(entries, movedId, requested)
        expect(move.order.findIndex((item) => item.id === movedId)).toBe(move.targetPosition - 1)
      }
    }
  })
})
