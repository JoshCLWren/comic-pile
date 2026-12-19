/**
 * Reader-facing display and relationship helpers for shared Reading List
 * definitions (#7356). Relationship resolution uses only verified fields the
 * server returns for the signed-in reader; missing participation never proves
 * an order is new.
 */

import { isNumber } from '../../utils/runtimeChecks'

export type SharedDefinitionRelationshipKind = 'following' | 'authored' | 'unfollowed' | 'unresolved'

export interface SharedDefinitionRelationship {
  kind: SharedDefinitionRelationshipKind
  /** Verified live personal Reading List ID, or null when none is known. */
  personalListId: number | null
}

/** Accept only a positive safe integer as a live personal Reading List ID. */
export function livePersonalListId(value: number | null | undefined): number | null {
  return isNumber(value) && Number.isSafeInteger(value) && value > 0 ? value : null
}

/** Plain-language order label; never expose the raw stored mode value. */
export function sharedOrderModeLabel(mode: string): string {
  if (mode === 'strict') return 'Strict order'
  if (mode === 'loose') return 'Loose order'
  if (mode === 'unordered') return 'Any order'
  return 'Shared order'
}

/**
 * Resolve what the reader can do with one shared definition.
 *
 * A live personal list always wins, including a creator's original with no
 * adoption row. An authored definition with no live personal copy is never
 * offered back as a new adoption. Only an unfollowed order the reader did not
 * author is addable.
 */
export function sharedDefinitionRelationship(item: {
  my_adoption_id?: number | null
  my_custom_cbl_list_id?: number | null
  is_authority?: boolean
}): SharedDefinitionRelationship {
  const personalListId = livePersonalListId(item.my_custom_cbl_list_id)
  if (personalListId !== null) {
    return {
      kind: item.is_authority && item.my_adoption_id == null ? 'authored' : 'following',
      personalListId,
    }
  }
  if (item.is_authority) return { kind: 'authored', personalListId: null }
  if (item.my_adoption_id != null) return { kind: 'unresolved', personalListId: null }
  return { kind: 'unfollowed', personalListId: null }
}
