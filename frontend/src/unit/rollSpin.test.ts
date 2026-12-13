/**
 * #6046 — the B3 spin targets the authoritative response, never a local draw.
 *
 * Every denomination and every real face is resolved from a snapshot taken at
 * command time. Reordered, refreshed, partial and recovered pools cannot
 * retarget a spin to a comic that was not the returned winner.
 */
import { describe, expect, it } from 'vitest'
import {
  getRollDisplayFace,
  getRollSettleIdentity,
  resolveRollLandingSequence,
  resolveRollWinningFace,
  snapshotRollFaces,
  type RollFaceSnapshot,
} from '../pages/RollPage/rollSpin'
import type { DiceFaceArt } from '../components/diceTypes'

const DICE = [2, 4, 6, 8, 10, 12, 20] as const

function fullPool(sides: number): DiceFaceArt[] {
  return Array.from({ length: sides }, (_, index) => ({
    face: index + 1,
    issueId: index === 0 ? 0 : 1000 + index,
    threadId: 9000 + index,
    coverUrl: `https://covers.test/iss6046-${sides}-${index + 1}.jpg`,
    identityLabel: `Series ${index + 1} #${index === 0 ? 0 : index + 1}`,
  }))
}

describe('authoritative Roll spin target (#6046)', () => {
  it('resolves every face of every production denomination from the result', () => {
    for (const sides of DICE) {
      for (let face = 1; face <= sides; face += 1) {
        const snapshot = snapshotRollFaces(fullPool(sides), sides)
        expect(resolveRollWinningFace(snapshot, {
          thread_id: 9000 + face - 1,
          issue_id: face === 1 ? 0 : 1000 + face - 1,
          result: face,
        })).toBe(face)
      }
    }
  })

  it('keeps issue zero exact and exposes the snapshot identity with the face', () => {
    const snapshot = snapshotRollFaces(fullPool(6), 6)
    const face = resolveRollWinningFace(snapshot, { thread_id: 9000, issue_id: 0, result: 1 })
    expect(face).toBe(1)
    expect(getRollSettleIdentity(snapshot, face ?? 0)).toEqual({
      face: 1,
      issueId: 0,
      threadId: 9000,
      identityLabel: 'Series 1 #0',
    })
  })

  it('prefers returned identity when the live pool was reordered before the response', () => {
    const atCommand = fullPool(6)
    const snapshot = snapshotRollFaces(atCommand, 6)
    const refreshed = [...atCommand].reverse().map((entry, index) => ({ ...entry, face: index + 1 }))
    expect(snapshotRollFaces(refreshed, 6).faces[0]?.threadId).toBe(atCommand[5]?.threadId)
    // The response still names the comic that was on face 2 at command time.
    expect(resolveRollWinningFace(snapshot, {
      thread_id: atCommand[1]?.threadId ?? null,
      issue_id: null,
      result: 5,
    })).toBe(2)
  })

  it('falls back to returned issue identity when thread metadata is absent', () => {
    const snapshot = snapshotRollFaces(fullPool(12), 12)
    expect(resolveRollWinningFace(snapshot, {
      thread_id: null,
      issue_id: 1007,
      result: 2,
    })).toBe(8)
  })

  it('honours a partial pool and never settles on an unmapped face', () => {
    const partial = fullPool(12).slice(0, 3)
    const snapshot = snapshotRollFaces(partial, 12)
    expect(resolveRollWinningFace(snapshot, { thread_id: 9002, issue_id: null, result: 3 })).toBe(3)
    expect(resolveRollWinningFace(snapshot, { thread_id: null, issue_id: null, result: 9 })).toBeNull()
  })

  it('never fabricates eligibility from an empty or one-face pool', () => {
    expect(resolveRollWinningFace(snapshotRollFaces([], 20), {
      thread_id: null, issue_id: null, result: 2,
    })).toBeNull()
    const single = snapshotRollFaces(fullPool(2).slice(0, 1), 2)
    expect(resolveRollWinningFace(single, { thread_id: 9000, issue_id: 0, result: 1 })).toBe(1)
    expect(resolveRollWinningFace(single, { thread_id: null, issue_id: null, result: 2 })).toBeNull()
  })

  it('rejects missing, stale and out-of-range responses instead of guessing', () => {
    const snapshot = snapshotRollFaces(fullPool(6), 6)
    expect(resolveRollWinningFace(snapshot, null)).toBeNull()
    expect(resolveRollWinningFace(snapshot, { thread_id: null, issue_id: null, result: undefined })).toBeNull()
    expect(resolveRollWinningFace(snapshot, { thread_id: null, issue_id: null, result: 7 })).toBeNull()
    // Unknown metadata still leaves the authoritative numeric result usable.
    expect(resolveRollWinningFace(snapshot, { thread_id: 42, issue_id: 42, result: 3 })).toBe(3)
    // A recovered offer with real identity still wins when the numeric result
    // belongs to a different die.
    expect(resolveRollWinningFace(snapshot, { thread_id: 9004, issue_id: null, result: 99 })).toBe(5)
  })

  it('bounds the presentation face without inventing a winner', () => {
    expect(getRollDisplayFace(null, 2)).toBe(1)
    expect(getRollDisplayFace(2, 2)).toBe(2)
    expect(getRollDisplayFace(3, 2)).toBe(2)
    expect(getRollDisplayFace(20, 6)).toBe(6)
  })

  it('returns a fully empty identity for a face that is not in the snapshot', () => {
    // SAFETY: a manually sparse snapshot is intentional here: the real resolver pads every
    // face, so this is the only way to exercise the defensive unmapped-face path.
    const sparse: RollFaceSnapshot = { sides: 6, faces: [] }
    expect(getRollSettleIdentity(sparse, 4)).toEqual({
      face: 4,
      issueId: null,
      threadId: null,
      identityLabel: null,
    })
    expect(resolveRollWinningFace(sparse, {
      thread_id: null, issue_id: null, result: 4,
    })).toBeNull()
  })
})
