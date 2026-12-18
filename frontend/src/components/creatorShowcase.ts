import type { CreatorShowcaseIssue, CreatorShowcaseResponse } from '../services/api-creators'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import type { AmbientCoverReference } from './ambientCoverPlan'

/** Exhibition floor (#7223/#7225): six distinct rated comics and covers. */
export const CREATOR_EXHIBIT_MIN_COVERS = 6
/** Maximum distinct covers one creator exhibit may paint (#7224). */
export const CREATOR_EXHIBIT_MAX_COVERS = 64

export type CreatorExhibitIssue = CreatorShowcaseIssue & { cover_url: string }

export interface CreatorExhibit {
  key: string
  creatorKey: string
  title: string
  roles: string[]
  averageRating: number | null
  ratingsCount: number
  issues: CreatorExhibitIssue[]
  /** Changes when the creator's qualifying population or art changes. */
  signature: string
}

const ROLE_ORDER = ['writer', 'artist', 'penciler', 'inker', 'colorist', 'letterer', 'cover'] as const

const ROLE_LABELS = new Map([
  ['writer', 'Writer'],
  ['artist', 'Artist'],
  ['penciler', 'Penciler'],
  ['penciller', 'Penciler'],
  ['inker', 'Inker'],
  ['colorist', 'Colorist'],
  ['letterer', 'Letterer'],
  ['cover', 'Cover artist'],
  ['cover artist', 'Cover artist'],
])

function normalizeRole(role: string): string {
  const normalized = role.trim().toLowerCase().replace(/\s+/g, ' ')
  if (normalized === 'cover artist') return 'cover'
  if (normalized === 'penciller') return 'penciler'
  return normalized
}

function humanizeRole(role: string): string {
  return role
    .split(/[\s_-]+/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(' ')
}

/** Human-readable credited roles in stable canonical order, deduplicated. */
export function formatCreatorRoles(roles: readonly string[]): string {
  const unique = new Set<string>()
  for (const raw of roles) {
    const role = normalizeRole(raw)
    if (role) unique.add(role)
  }
  const ordered: string[] = []
  for (const role of ROLE_ORDER) {
    if (unique.delete(role)) ordered.push(ROLE_LABELS.get(role) ?? humanizeRole(role))
  }
  for (const role of Array.from(unique).sort()) {
    ordered.push(ROLE_LABELS.get(role) ?? humanizeRole(role))
  }
  return ordered.join(' / ')
}

function compactCover(issue: CreatorShowcaseIssue): string | null {
  return coverUrlForDisplay(issue.cover_url, 'compact')
}

/**
 * Build the Roll creator exhibits from a showcase response (#7225).
 *
 * Only ranked creator scenes qualify: the unranked mixed fallback is never a
 * creator exhibit. Each scene must carry at least six distinct personally
 * rated comics and six distinct usable covers, and never more than 64 covers.
 * The full qualifying population stats come from the scene, never the visible
 * tile count.
 */
export function buildCreatorExhibits(
  data: CreatorShowcaseResponse | null | undefined,
): CreatorExhibit[] {
  if (!data) return []
  const exhibits: CreatorExhibit[] = []
  for (const scene of data.scenes) {
    if ((scene.ratings_count ?? 0) < CREATOR_EXHIBIT_MIN_COVERS) continue
    const seen = new Set<string>()
    const issues: CreatorExhibitIssue[] = []
    for (const issue of scene.issues) {
      if (issue.effective_rating == null) continue
      const compact = compactCover(issue)
      if (!compact || !issue.cover_url || seen.has(compact)) continue
      seen.add(compact)
      issues.push({ ...issue, cover_url: issue.cover_url })
      if (issues.length >= CREATOR_EXHIBIT_MAX_COVERS) break
    }
    if (issues.length < CREATOR_EXHIBIT_MIN_COVERS) continue
    const roles = scene.credited_roles ?? []
    exhibits.push({
      key: scene.canonical_creator_key,
      creatorKey: scene.canonical_creator_key,
      title: scene.display_name,
      roles,
      averageRating: scene.average_rating,
      ratingsCount: scene.ratings_count,
      issues,
      signature: JSON.stringify([
        scene.canonical_creator_key,
        scene.display_name,
        roles,
        scene.average_rating,
        scene.ratings_count,
        issues.map((issue) => [issue.issue_id, issue.cover_url]),
      ]),
    })
  }
  return exhibits
}

/** Drop failed covers for one scene; remaining covers backfill the wall. */
export function filterExhibitIssues(
  exhibit: CreatorExhibit,
  broken: ReadonlySet<string> | undefined,
): CreatorExhibitIssue[] {
  if (!broken || broken.size === 0) return exhibit.issues
  return exhibit.issues.filter((issue) => {
    const compact = compactCover(issue)
    return compact !== null && !broken.has(compact)
  })
}

export function exhibitCovers(issues: readonly CreatorExhibitIssue[]): AmbientCoverReference[] {
  return issues.map((issue) => ({ id: issue.issue_id, coverUrl: issue.cover_url }))
}

export function isExhibitEligible(issues: readonly CreatorExhibitIssue[]): boolean {
  return issues.length >= CREATOR_EXHIBIT_MIN_COVERS
}
