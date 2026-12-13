import type { DiceFaceArt, DiceSide } from '../components/diceTypes'
import { diceSpecialFaceLabel, type DiceSpecialFace } from '../components/diceSpecialFaces'

export type FixturePoolMode = 'full' | 'partial' | 'missing' | 'zero' | 'empty'
export type FixtureFaceMode = 'comics' | 'actions'

function fixtureCoverDataUri(sides: DiceSide, face: number, issueId: number): string {
  const hue = (face * 47) % 360
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">
    <rect width="400" height="600" fill="hsl(${hue} 68% 42%)"/>
    <rect x="0" y="100" width="400" height="400" fill="none" stroke="#161c24" stroke-width="18"/>
    <text x="200" y="150" text-anchor="middle" font-family="sans-serif" font-size="42" font-weight="bold" fill="#ffffff">UP ▲</text>
    <text x="200" y="235" text-anchor="middle" font-family="sans-serif" font-size="46" font-weight="bold" fill="#ffffff">d${sides} · FACE ${face}</text>
    <text x="200" y="320" text-anchor="middle" font-family="sans-serif" font-size="56" font-weight="bold" fill="#ffffff">ISSUE #${issueId}</text>
    <circle cx="200" cy="400" r="48" fill="#161c24" opacity="0.8"/>
  </svg>`
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
}

function comicFixture(sides: DiceSide, mode: FixturePoolMode, face: number): DiceFaceArt {
  const issueId = mode === 'zero' && face === 1 ? 0 : 1000 + face
  return {
    face,
    issueId,
    threadId: 9000 + face,
    coverUrl: mode === 'missing' && face === 1 ? null : fixtureCoverDataUri(sides, face, issueId),
    identityLabel: `Fixture issue #${issueId} on face ${face}`,
  }
}

function actionFixture(
  face: number,
  action: DiceSpecialFace,
): DiceFaceArt {
  return {
    face,
    issueId: null,
    threadId: null,
    coverUrl: null,
    identityLabel: diceSpecialFaceLabel(action),
    action,
  }
}

function targetFor(comic: DiceFaceArt | undefined, reason: string) {
  if (!comic || comic.issueId == null) return undefined
  return {
    issueId: comic.issueId,
    threadId: comic.threadId ?? null,
    identityLabel: comic.identityLabel ?? `Issue #${comic.issueId}`,
    reason,
  }
}

/**
 * Playground fixtures for the real renderer. `actions` deliberately places
 * typed special faces on genuine vacancies of the selected solid so the mark,
 * lower third and fallback can be inspected before the runtime consumer lands.
 * It is a dev harness, never a production face source.
 */
export function buildFixtureFaceArt(
  sides: DiceSide,
  mode: FixturePoolMode,
  faceMode: FixtureFaceMode = 'comics',
): DiceFaceArt[] {
  if (mode === 'empty') return []
  const occupied = faceMode === 'actions'
    ? Math.min(sides, Math.max(2, sides - 4))
    : mode === 'partial' ? Math.ceil(sides / 2) : sides
  const comics = Array.from({ length: occupied }, (_, index) =>
    comicFixture(sides, mode, index + 1))
  if (faceMode === 'comics') return comics

  const vacancies = Math.max(0, sides - comics.length)
  const ranked: DiceSpecialFace[] = []
  const deepTarget = targetFor(comics[0], 'oldest last read')
  const finishTarget = targetFor(comics[1], 'closest to finishing')
  if (deepTarget) ranked.push({ kind: 'deep-cut', target: deepTarget })
  if (finishTarget) ranked.push({ kind: 'finish-him', target: finishTarget })
  const actions: DiceSpecialFace[] = [
    ...ranked,
    ...Array.from({ length: Math.max(0, vacancies - ranked.length) }, () => ({ kind: 'roll-again' as const })),
  ].slice(0, vacancies)
  return [
    ...comics,
    ...actions.map((action, index) => actionFixture(comics.length + index + 1, action)),
  ]
}
