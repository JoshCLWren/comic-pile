import { describe, expect, it } from 'vitest'
import { buildFixtureFaceArt } from '../devtools/dicePlaygroundFixtures'
import { resolveDiceFaceArt } from '../components/diceFaceArt'

describe('dice playground action fixtures', () => {
  it.each([6, 8, 10, 12, 20] as const)(
    'shows every typed action at its exact d%i face without reusing comic faces',
    (sides) => {
      const art = buildFixtureFaceArt(sides, 'full', 'actions')
      const faces = resolveDiceFaceArt(art, sides)
      const actions = faces.filter((face) => face.state === 'action')

      expect(art.map((entry) => entry.face)).toEqual(
        Array.from({ length: sides }, (_, index) => index + 1),
      )
      expect(actions.map((face) => face.action?.kind)).toEqual([
        'deep-cut',
        'finish-him',
        'roll-again',
        'roll-again',
      ])
      const comicIssueIds = new Set(
        faces.filter((face) => face.state === 'art').map((face) => face.issueId),
      )
      for (const action of actions) {
        if (!action.action || action.action.kind === 'roll-again') continue
        expect(comicIssueIds.has(action.action.target?.issueId ?? -1)).toBe(true)
      }
    },
  )

  it('keeps existing comic, missing-cover and zero-id fixtures intact', () => {
    const full = resolveDiceFaceArt(buildFixtureFaceArt(6, 'full'), 6)
    expect(full.every((face) => face.state === 'art')).toBe(true)

    const missing = resolveDiceFaceArt(buildFixtureFaceArt(6, 'missing'), 6)
    expect(missing[0].state).toBe('missing-art')
    expect(missing.slice(1).every((face) => face.state === 'art')).toBe(true)

    const zero = resolveDiceFaceArt(buildFixtureFaceArt(6, 'zero'), 6)
    expect(zero[0].issueId).toBe(0)
    expect(zero[0].state).toBe('art')
  })

  it('keeps the action harness bounded on the smallest solids', () => {
    expect(buildFixtureFaceArt(2, 'full', 'actions').every((entry) => entry.action == null)).toBe(true)
    const d4 = resolveDiceFaceArt(buildFixtureFaceArt(4, 'full', 'actions'), 4)
    expect(d4.map((face) => face.state)).toEqual(['art', 'art', 'action', 'action'])
    expect(d4[2].action?.kind).toBe('deep-cut')
    expect(d4[3].action?.kind).toBe('finish-him')
    expect(buildFixtureFaceArt(20, 'empty', 'actions')).toEqual([])
  })
})
