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
    // Supplied identity that matches no displayed face fails safe: the numeric
    // result must not settle (and rate) a face that matches neither identifier.
    expect(resolveRollWinningFace(snapshot, { thread_id: 42, issue_id: 42, result: 3 })).toBeNull()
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

  // #6793: the authoritative landing sequence (#6791) against the snapshot.
  function actionPool(): DiceFaceArt[] {
    const faces = fullPool(6)
    faces[4] = {
      face: 5,
      issueId: null,
      threadId: null,
      coverUrl: null,
      identityLabel: 'Roll Again',
      action: { kind: 'roll-again' },
    }
    faces[5] = {
      face: 6,
      issueId: 1001,
      threadId: 9001,
      coverUrl: null,
      identityLabel: 'Series 2 #2',
      action: {
        kind: 'deep-cut',
        target: { issueId: 1001, threadId: 9001, reason: 'oldest unread' },
      },
    }
    return faces
  }

  it('plays a typed Roll Again landing before the resolving comic face (#6793)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1002,
      result: 3,
      face_landings: [5],
      resolving_face: 3,
      direct_face: 3,
    })
    expect(sequence?.resolvingFace).toBe(3)
    expect(sequence?.directFace).toBe(3)
    expect(sequence?.steps.map((step) => step.face)).toEqual([5, 3])
    expect(sequence?.steps[0]).toMatchObject({
      action: { kind: 'roll-again' },
      isResolving: false,
      issueId: null,
    })
    expect(sequence?.steps[1]).toMatchObject({
      isResolving: true,
      issueId: 1002,
      threadId: 9002,
    })
  })

  it('repeats an action landing and drops a duplicated resolving landing (#6793)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1002,
      result: 3,
      face_landings: [5, 5, 3],
      resolving_face: 3,
      direct_face: 3,
    })
    expect(sequence?.steps.map((step) => step.face)).toEqual([5, 5, 3])
  })

  it('resolves a ranked action face to its exact target comic (#6793)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9001,
      issue_id: 1001,
      result: 2,
      face_landings: [5, 6],
      resolving_face: 6,
      direct_face: 2,
    })
    expect(sequence?.resolvingFace).toBe(6)
    expect(sequence?.directFace).toBe(2)
    expect(sequence?.steps.map((step) => step.face)).toEqual([5, 6])
    expect(sequence?.steps[1]).toMatchObject({
      isResolving: true,
      issueId: 1001,
      threadId: 9001,
      reason: 'oldest unread',
    })
    expect(sequence?.steps[1]?.action).toMatchObject({ kind: 'deep-cut' })
  })

  it('lets identity win over a stale resolving face and drops unmapped landings (#6793)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9001,
      issue_id: 1001,
      result: 4,
      face_landings: [99, 5],
      resolving_face: 4,
      direct_face: 4,
    })
    expect(sequence?.resolvingFace).toBe(2)
    expect(sequence?.steps.map((step) => step.face)).toEqual([5, 2])
  })

  it('plays one landing when a snooze left the winner on another face (#8167)', () => {
    // The die still on screen lost the snoozed comic on face 2 and keeps its old
    // numbers. The server renumbered, so its face 4 is face 5 here.
    const snapshot = snapshotRollFaces(fullPool(6).filter((entry) => entry.face !== 2), 6)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9004,
      issue_id: 1004,
      result: 4,
      face_landings: [4],
      resolving_face: 4,
      direct_face: 4,
    })
    expect(sequence?.steps.map((step) => step.face)).toEqual([5])
  })

  it('requires every supplied identifier to match exactly, never a mismatched pair (#6793)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    // Same thread, different issue: face 3 is thread 9002 / issue 1002, but the
    // rated landing is thread 9002 / issue 1001. OR-matching accepted face 3,
    // displaying one comic while rating another.
    expect(resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1001,
      result: 3,
      face_landings: [5],
      resolving_face: 3,
      direct_face: 3,
    })).toBeNull()
    // Same issue, different thread: face 2 is thread 9001 / issue 1001, but the
    // rated landing is thread 9002 / issue 1001.
    expect(resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1001,
      result: 2,
      face_landings: [5],
      resolving_face: 2,
      direct_face: 2,
    })).toBeNull()
    // The exact supplied pair still resolves to its face.
    expect(resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1002,
      result: 3,
      face_landings: [5],
      resolving_face: 3,
      direct_face: 3,
    })?.resolvingFace).toBe(3)
  })

  it('fails safe when the supplied identifiers match no displayed face (#6860)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    // No face is thread 9002 / issue 1001: face 3 is thread 9002 / issue 1002
    // and face 2 is thread 9001 / issue 1001. The numeric result (4) points at
    // face 4 (thread 9003 / issue 1003), which matches neither identifier.
    const response = {
      thread_id: 9002,
      issue_id: 1001,
      result: 4,
      face_landings: [5],
      resolving_face: 4,
      direct_face: 4,
    }
    expect(resolveRollLandingSequence(snapshot, response)).toBeNull()
    expect(resolveRollWinningFace(snapshot, response)).toBeNull()
    // The numeric result must not settle on a face that matches only one
    // identifier either (face 3 shares the thread, face 2 shares the issue).
    expect(resolveRollLandingSequence(snapshot, { ...response, result: 3 })).toBeNull()
    expect(resolveRollLandingSequence(snapshot, { ...response, result: 2 })).toBeNull()
  })

  it('bounds animated landings and rejects an out-of-range direct face (#6793)', () => {
    const snapshot = snapshotRollFaces(actionPool(), 6)
    const bounded = resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1002,
      result: 3,
      face_landings: Array.from({ length: 12 }, () => 5),
      resolving_face: 3,
      direct_face: 3,
    })
    expect(bounded?.steps).toHaveLength(9)
    expect(bounded?.steps.map((step) => step.face)).toEqual([5, 5, 5, 5, 5, 5, 5, 5, 3])

    const outOfRange = resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1002,
      result: 3,
      face_landings: [5],
      resolving_face: 3,
      direct_face: 99,
    })
    expect(outOfRange?.directFace).toBeNull()

    // An unnamed direct face stays null: the numeric result is a die position,
    // not the final comic's face, so it is never presented as one.
    const noDirect = resolveRollLandingSequence(snapshot, {
      thread_id: 9002,
      issue_id: 1002,
      result: 3,
    })
    expect(noDirect?.resolvingFace).toBe(3)
    expect(noDirect?.directFace).toBeNull()
  })

  it('lands once when a snoozed series ahead of the winner shifts the resolving face (#8167)', () => {
    // Server numbered the new die without the snoozed series, so the winner is
    // at resolving_face 2. The client snapshot still shows the old die with the
    // snoozed series removed, leaving the winner one face later at face 3.
    const faces: DiceFaceArt[] = [
      { face: 1, issueId: 1001, threadId: 9001, coverUrl: 'a.jpg', identityLabel: 'A #1' },
      { face: 2, issueId: 1002, threadId: 9002, coverUrl: 'b.jpg', identityLabel: 'B #1' },
      { face: 3, issueId: 1003, threadId: 9003, coverUrl: 'c.jpg', identityLabel: 'C #1' },
    ]
    const snapshot = snapshotRollFaces(faces, 3)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9003,
      issue_id: 1003,
      result: 3,
      face_landings: [2], // ends with server resolving_face
      resolving_face: 2,  // server new-die numbering
      direct_face: 2,
    })
    // Single landing: the server's final landing must not survive as an extra
    // intermediate step when it differs from the identity-resolved face.
    expect(sequence?.steps.map((step) => [step.face, step.isResolving])).toEqual([[3, true]])
    expect(sequence?.resolvingFace).toBe(3)
  })

  it('keeps intermediate landings that differ from resolving_face (#8167)', () => {
    const faces: DiceFaceArt[] = [
      { face: 1, issueId: 1001, threadId: 9001, coverUrl: 'a.jpg', identityLabel: 'A #1' },
      { face: 2, issueId: 1002, threadId: 9002, coverUrl: 'b.jpg', identityLabel: 'B #1' },
      { face: 3, issueId: 1003, threadId: 9003, coverUrl: 'c.jpg', identityLabel: 'C #1' },
    ]
    const snapshot = snapshotRollFaces(faces, 3)
    const sequence = resolveRollLandingSequence(snapshot, {
      thread_id: 9003,
      issue_id: 1003,
      result: 3,
      face_landings: [1, 2], // 1 is a real intermediate; 2 is server resolving_face
      resolving_face: 2,
      direct_face: 2,
    })
    expect(sequence?.steps.map((step) => [step.face, step.isResolving])).toEqual([
      [1, false],
      [3, true],
    ])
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
