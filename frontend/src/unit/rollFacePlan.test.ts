/**
 * #6793 — the authoritative typed face plan (#6791) projected onto renderer
 * face descriptors (#6792) without choosing targets or changing eligibility.
 */
import { describe, expect, it } from 'vitest'
import {
  countActionFaces,
  diceFaceArtFromPlan,
  diceSpecialFaceFromPlanFace,
} from '../pages/RollPage/rollFacePlan'
import type { RollFacePlan } from '../services/rollResourcesApi'
import type { IssueCard } from '../services/issueCardsApi'
import type { RollPoolThread } from '../types/roll'
import { cast } from '../utils/cast'

// SAFETY: the projection reads only issue_id, thread_title, issue_number and cover_image_url.
const card101 = cast<IssueCard>({
  issue_id: 101,
  thread_id: 1,
  thread_title: 'Alpha',
  issue_number: '1',
  cover_image_url: 'https://covers.test/101.jpg',
})
// SAFETY: same partial-card boundary as card101 above.
const card102 = cast<IssueCard>({
  issue_id: 102,
  thread_id: 2,
  thread_title: 'Beta',
  issue_number: '4',
  cover_image_url: null,
})

const pool: RollPoolThread[] = [
  { id: 1, title: 'Alpha', issue_id: 101, issue_number: '1' },
  { id: 2, title: 'Beta', issue_id: 102, issue_number: '4' },
]

const plan: RollFacePlan = {
  die: 6,
  comic_count: 2,
  requires_roll: true,
  resolving_faces: [1, 2],
  faces: [
    { number: 1, kind: 'comic', thread_id: 1, issue_id: 101 },
    { number: 2, kind: 'comic', thread_id: 2, issue_id: 102 },
    { number: 3, kind: 'roll_again' },
    { number: 4, kind: 'deep_cut', thread_id: 2, issue_id: 102, reason: 'oldest unread' },
    { number: 5, kind: 'finish_him' },
    { number: 6, kind: 'comic', thread_id: 1, issue_id: 101 },
  ],
}

const cardByIssueId = new Map<number, IssueCard>([
  [101, card101],
  [102, card102],
])

describe('diceFaceArtFromPlan (#6793)', () => {
  it('maps comic faces to their exact card identity and cover', () => {
    const faces = diceFaceArtFromPlan(plan, pool, cardByIssueId)
    expect(faces[0]).toEqual({
      face: 1,
      issueId: 101,
      threadId: 1,
      coverUrl: 'https://covers.test/101.jpg',
      identityLabel: 'Alpha #1',
      action: null,
    })
    expect(faces[1]).toMatchObject({ face: 2, issueId: 102, threadId: 2, identityLabel: 'Beta #4' })
  })

  it('carries the typed Roll Again descriptor with no comic identity', () => {
    const faces = diceFaceArtFromPlan(plan, pool, cardByIssueId)
    expect(faces[2]).toEqual({
      face: 3,
      issueId: null,
      threadId: null,
      coverUrl: null,
      identityLabel: undefined,
      action: { kind: 'roll-again' },
    })
  })

  it('carries a ranked action target exactly as planned, never chosen locally', () => {
    const faces = diceFaceArtFromPlan(plan, pool, cardByIssueId)
    expect(faces[3]?.action).toEqual({
      kind: 'deep-cut',
      target: { issueId: 102, threadId: 2, reason: 'oldest unread' },
    })
    expect(faces[3]).toMatchObject({ face: 4, issueId: 102, threadId: 2, identityLabel: 'Beta #4' })
  })

  it('omits the target property entirely when the plan names none', () => {
    const faces = diceFaceArtFromPlan(plan, pool, cardByIssueId)
    expect(faces[4]?.action).toEqual({ kind: 'finish-him' })
    expect(faces[4]?.action && 'target' in faces[4].action).toBe(false)
    expect(faces[4]).toMatchObject({ face: 5, issueId: null, threadId: null })
  })

  it('counts action faces separately from comic faces', () => {
    expect(countActionFaces(plan)).toBe(3)
    expect(countActionFaces(null)).toBe(0)
    expect(countActionFaces(undefined)).toBe(0)
  })

  it('returns no special descriptor for a comic plan face', () => {
    expect(diceSpecialFaceFromPlanFace({ number: 1, kind: 'comic', thread_id: 1, issue_id: 101 })).toBeNull()
    expect(diceSpecialFaceFromPlanFace({ number: 3, kind: 'roll_again' })).toEqual({ kind: 'roll-again' })
  })
})
