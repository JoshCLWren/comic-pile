import { describe, expect, it } from 'vitest'
import {
  getDiceFaceCount,
  getWinningDiceFaceArt,
  resolveDiceFaceArt,
} from '../components/diceFaceArt'
import { DICE_LADDER } from '../components/diceLadder'
import type { DiceFaceArt } from '../components/diceTypes'

const REAL_SOLIDS = DICE_LADDER

/** Fixture issue ids: face 0 keeps id 0 (the roll-again face); others offset into a distinct id range. */
const FIXTURE_ISSUE_ID_OFFSET = 100

function exactFaces(sides: number): DiceFaceArt[] {
  return Array.from({ length: getDiceFaceCount(sides) }, (_, index) => ({
    face: index + 1,
    issueId: index === 0 ? 0 : index + FIXTURE_ISSUE_ID_OFFSET,
    threadId: 700 + index,
    coverUrl: `https://covers.test/${sides}/${index + 1}.jpg`,
    identityLabel: `Issue #${index === 0 ? 0 : index + FIXTURE_ISSUE_ID_OFFSET}`,
  }))
}

describe('comic-faced dice artwork resolution', () => {
  it('maps every occupied face on all seven real solids without losing issue 0', () => {
    for (const sides of REAL_SOLIDS) {
      const faces = resolveDiceFaceArt(exactFaces(sides), sides)
      expect(faces).toHaveLength(sides)
      faces.forEach((face, index) => {
        expect(face.face).toBe(index + 1)
        expect(face.state).toBe('art')
        expect(face.issueId).toBe(index === 0 ? 0 : index + FIXTURE_ISSUE_ID_OFFSET)
        expect(face.threadId).toBe(700 + index)
        expect(face.coverUrl).toBe(`https://covers.test/${sides}/${index + 1}.jpg`)
      })
    }
  })

  it('sets the winning face from the authoritative value for every solid', () => {
    for (const sides of REAL_SOLIDS) {
      const art = exactFaces(sides)
      for (const value of [1, Math.ceil(sides / 2), sides]) {
        const winner = getWinningDiceFaceArt(art, sides, value)
        expect(winner.face).toBe(value)
        expect(winner.issueId).toBe(value === 1 ? 0 : value - 1 + FIXTURE_ISSUE_ID_OFFSET)
        expect(winner.state).toBe('art')
      }
    }
  })

  it('keeps d2 strictly binary for stale or out-of-range results', () => {
    const art = exactFaces(2)
    expect(getWinningDiceFaceArt(art, 2, 1).face).toBe(1)
    expect(getWinningDiceFaceArt(art, 2, 2).face).toBe(2)
    expect(getWinningDiceFaceArt(art, 2, 3).face).toBe(1)
    expect(getWinningDiceFaceArt(art, 2, 0).face).toBe(1)
    expect(getWinningDiceFaceArt(art, 2, Number.NaN).face).toBe(1)
  })

  it('distinguishes unused faces from occupied faces with missing artwork', () => {
    const faces = resolveDiceFaceArt(
      [
        {
          face: 1,
          issueId: 0,
          threadId: 42,
          coverUrl: null,
          identityLabel: 'Issue #0',
        },
        {
          face: 2,
          issueId: 101,
          threadId: 43,
          coverUrl: 'https://covers.test/101.jpg',
        },
      ],
      6,
    )

    expect(faces.map((face) => face.state)).toEqual([
      'missing-art',
      'art',
      'unused',
      'unused',
      'unused',
      'unused',
    ])
    expect(faces[0].issueId).toBe(0)
    expect(faces[0].threadId).toBe(42)
    expect(faces[2].coverUrl).toBeNull()
    expect(faces[2].issueId).toBeNull()
  })

  it('honors empty and one-candidate pools', () => {
    expect(resolveDiceFaceArt([], 12).every((face) => face.state === 'unused')).toBe(true)
    const one = resolveDiceFaceArt(
      [{ face: 1, issueId: 0, threadId: 1, coverUrl: 'https://covers.test/zero.jpg' }],
      20,
    )
    expect(one[0].state).toBe('art')
    expect(one[0].issueId).toBe(0)
    expect(one.slice(1).every((face) => face.state === 'unused')).toBe(true)
    expect(getWinningDiceFaceArt([], 2, 1).state).toBe('unused')
  })

  it('ignores descriptors for faces that do not exist on the solid', () => {
    const faces = resolveDiceFaceArt(
      [
        { face: 0, issueId: 1, coverUrl: 'https://covers.test/bad-0.jpg' },
        { face: 1.5, issueId: 2, coverUrl: 'https://covers.test/bad-1.jpg' },
        { face: 7, issueId: 7, coverUrl: 'https://covers.test/bad-7.jpg' },
        { face: 3, issueId: 3, coverUrl: 'https://covers.test/good.jpg' },
      ],
      6,
    )
    expect(faces.filter((face) => face.state === 'art')).toHaveLength(1)
    expect(faces[2].coverUrl).toBe('https://covers.test/good.jpg')
  })

  it('falls back to six faces for an unsupported die size', () => {
    expect(getDiceFaceCount(7)).toBe(6)
    expect(resolveDiceFaceArt(exactFaces(6), 7)).toHaveLength(6)
  })

  it.each(['roll-again', 'deep-cut', 'finish-him'] as const)(
    'resolves a typed %s face at its exact index on every supported solid',
    (kind) => {
      for (const sides of [...REAL_SOLIDS, 30, 50, 100]) {
        const action = kind === 'roll-again'
          ? { kind }
          : { kind, target: { issueId: 0, threadId: 42, identityLabel: 'Issue zero', reason: 'oldest' } }
        const faces = resolveDiceFaceArt(
          [{ face: 2, issueId: null, threadId: null, coverUrl: null, action }],
          sides,
        )
        expect(faces).toHaveLength(sides)
        expect(faces[1]).toMatchObject({ face: 2, state: 'action', action })
        expect(faces[0].state).toBe('unused')
        expect(faces.slice(2).every((face) => face.state === 'unused')).toBe(true)
      }
    },
  )

  it('keeps action, artwork, missing cover and unused faces distinct on one die', () => {
    const faces = resolveDiceFaceArt(
      [
        { face: 1, issueId: 0, threadId: 1, coverUrl: 'https://covers.test/zero.jpg' },
        { face: 2, issueId: 101, threadId: 2, coverUrl: null },
        { face: 3, issueId: null, coverUrl: null, action: { kind: 'deep-cut', target: { issueId: 101 } } },
        { face: 5, issueId: null, coverUrl: null, action: { kind: 'roll-again' } },
        { face: 6, issueId: null, coverUrl: null, action: { kind: 'finish-him' } },
      ],
      6,
    )

    expect(faces.map((face) => face.state)).toEqual([
      'art',
      'missing-art',
      'action',
      'unused',
      'action',
      'action',
    ])
    expect(faces[0].issueId).toBe(0)
    expect(faces[2].action?.kind).toBe('deep-cut')
    expect(faces[3].issueId).toBeNull()
    expect(faces[4].identityLabel).toBe('Roll Again')
    expect(getWinningDiceFaceArt(
      [{ face: 3, issueId: null, coverUrl: null, action: { kind: 'deep-cut', target: { issueId: 101 } } }],
      6,
      3,
    ).action?.kind).toBe('deep-cut')
  })

  it('ignores a malformed action instead of hiding a real cover state', () => {
    const faces = resolveDiceFaceArt(
      [
        // SAFETY: the renderer must tolerate unknown wire values, so an invalid kind is deliberate.
        { face: 1, issueId: 1, coverUrl: null, action: { kind: 'mystery' } as never },
        // SAFETY: same tolerance for a non-object action value from an older producer.
        { face: 2, issueId: 2, coverUrl: 'https://covers.test/2.jpg', action: 'roll-again' as never },
      ],
      6,
    )
    expect(faces[0].state).toBe('missing-art')
    expect(faces[0].action).toBeNull()
    expect(faces[1].state).toBe('art')
    expect(faces[1].action).toBeNull()
  })
})
