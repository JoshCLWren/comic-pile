import type { RollTagFilterDraft } from '../../hooks/useRollTagFilters'

/** The reader's physical/digital Roll choice, derived from saved tag filters (#6776). */
export type ReadingFormat = 'all' | 'physical' | 'digital'

/** The tag fields the format control needs; saved filter tags and catalog tags both fit. */
export interface FormatTag {
  id: number
  name: string
  normalized_name: string
  scope: string
}

/** The reader's own private `physical` tag, matched by its normalized name. */
export function isPhysicalTag(tag: FormatTag): boolean {
  return tag.scope === 'private' && tag.normalized_name === 'physical'
}

function others(ids: readonly number[], tagId: number): number[] {
  return ids.filter((id) => id !== tagId)
}

/**
 * The format the filters actually enforce, or `mixed` when physical is only
 * one of several Match any include tags, so digital comics can still roll.
 */
export function formatOf(draft: RollTagFilterDraft, physicalId: number): ReadingFormat | 'mixed' {
  if (draft.excludeTagIds.includes(physicalId)) return 'digital'
  if (!draft.includeTagIds.includes(physicalId)) return 'all'
  const required = draft.includeMode === 'all' || others(draft.includeTagIds, physicalId).length === 0
  return required ? 'physical' : 'mixed'
}

/** The result of choosing a format: a draft to apply, or one that first needs the reader's yes. */
export type FormatChange =
  | { kind: 'apply'; draft: RollTagFilterDraft }
  | { kind: 'needs-match-all'; draft: RollTagFilterDraft; otherIncludeCount: number }

/**
 * Apply one format choice and keep every unrelated tag constraint.
 *
 * All removes only the physical constraint and Digital excludes physical.
 * Physical includes it. When other include tags use Match any, physical alone
 * cannot be required, so the change switches to Match all and asks first
 * instead of silently widening the pool.
 */
export function withFormat(
  draft: RollTagFilterDraft,
  physicalId: number,
  format: ReadingFormat,
): FormatChange {
  const includeTagIds = others(draft.includeTagIds, physicalId)
  const excludeTagIds = others(draft.excludeTagIds, physicalId)
  if (format === 'all') return { kind: 'apply', draft: { ...draft, includeTagIds, excludeTagIds } }
  if (format === 'digital') {
    return { kind: 'apply', draft: { ...draft, includeTagIds, excludeTagIds: [...excludeTagIds, physicalId] } }
  }
  const next = { ...draft, includeTagIds: [...includeTagIds, physicalId], excludeTagIds }
  if (draft.includeMode === 'any' && includeTagIds.length > 0) {
    return {
      kind: 'needs-match-all',
      draft: { ...next, includeMode: 'all' },
      otherIncludeCount: includeTagIds.length,
    }
  }
  return { kind: 'apply', draft: next }
}
