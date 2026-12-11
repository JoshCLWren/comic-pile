import type { LibrarySearchKeyOptions } from '../query/librarySearchKeys'
import { isBoolean, isNumber, isObject, isString } from '../utils/runtimeChecks'

/**
 * Browse-state helpers for the owned Library search panel (#6645).
 *
 * The panel keeps only the reader's browse inputs and the row they last
 * opened. Roll's browser-owned pending selection lives under different keys
 * and is never read or written here.
 */

export type LibrarySelection = Pick<
  LibrarySearchKeyOptions,
  'tag' | 'character' | 'team' | 'creator' | 'story_arc'
>

export const SELECTION_KEYS = ['character', 'team', 'creator', 'story_arc', 'tag'] as const
/**
 * Panel browse state survives a details round trip within the browser tab, but
 * it belongs to one reader: the key is scoped to the signed-in user exactly
 * like `comic_pile_last_session_id_<user>`, so a different reader signing in on
 * the same tab can never restore the previous reader's query, facet/tag
 * selection or selected issue id.
 */
const STORAGE_KEY_PREFIX = 'comic-pile:library-search:v1'
/** Sessionless suffix used only while the signed-in reader is unresolved. */
const UNSCOPED_SUFFIX = 'anonymous'
/** Bound how many cached pages a restored row may walk; the server is bounded too. */
const MAX_RESTORED_PAGES = 50

/** Reader scope for the persisted panel state; `null` while auth is unresolved. */
export type LibraryPanelScope = number | null

/** Storage key for one reader's browse state. */
export function libraryPanelStorageKey(userId: LibraryPanelScope): string {
  return `${STORAGE_KEY_PREFIX}:${userId ?? UNSCOPED_SUFFIX}`
}

export interface StoredPanelState {
  open: boolean
  draft: string
  scope: 'library' | 'queue'
  selection: LibrarySelection
  selectedIssueId: number | null
  pagesLoaded: number
  returnFocus: boolean
}

/** Map a wire facet kind to the matching key option; unknown kinds are ignored. */
export function facetParam(kind: string): keyof LibrarySelection | undefined {
  switch (kind) {
    case 'character':
    case 'team':
    case 'creator':
    case 'story_arc':
    case 'tag':
      return kind
    default:
      return undefined
  }
}

/** Human label for a wire facet kind, falling back to the kind itself. */
export function groupLabel(kind: string): string {
  switch (kind) {
    case 'character':
      return 'Characters'
    case 'team':
      return 'Teams'
    case 'creator':
      return 'Creators'
    case 'story_arc':
      return 'Story arcs'
    case 'tag':
      return 'Your tags'
    default:
      return kind
  }
}

export const GROUP_ORDER = ['character', 'team', 'creator', 'story_arc', 'tag']

export function toggleValue(
  current: string | undefined,
  value: string,
): string | undefined {
  const selected = current ? current.split(',').filter(Boolean) : []
  const index = selected.indexOf(value)
  if (index >= 0) selected.splice(index, 1)
  else selected.push(value)
  return selected.length ? selected.join(',') : undefined
}

export function isSelected(current: string | undefined, value: string): boolean {
  return current ? current.split(',').includes(value) : false
}

/** Every selected facet value plus the title search counts as one active filter. */
export function countActiveFilters(selection: LibrarySelection, query: string): number {
  let count = query.trim() ? 1 : 0
  for (const key of SELECTION_KEYS) {
    const value = selection[key]
    if (value) count += value.split(',').filter(Boolean).length
  }
  return count
}

export function readStoredState(userId: LibraryPanelScope): StoredPanelState | null {
  try {
    const raw = sessionStorage.getItem(libraryPanelStorageKey(userId))
    if (!raw) return null
    // SAFETY: JSON.parse returns the shape this module wrote; every field is
    // validated with the shared runtime guards below before it is used.
    const parsed = JSON.parse(raw) as unknown
    if (!isObject(parsed)) return null

    const selection: LibrarySelection = {}
    if (isObject(parsed.selection)) {
      for (const key of SELECTION_KEYS) {
        const value = parsed.selection[key]
        if (isString(value)) selection[key] = value
      }
    }
    const pages = isNumber(parsed.pagesLoaded) ? Math.trunc(parsed.pagesLoaded) : 1
    return {
      open: isBoolean(parsed.open) ? parsed.open : false,
      draft: isString(parsed.draft) ? parsed.draft : '',
      scope: parsed.scope === 'queue' ? 'queue' : 'library',
      selection,
      selectedIssueId: isNumber(parsed.selectedIssueId) ? parsed.selectedIssueId : null,
      pagesLoaded: Math.min(Math.max(pages, 1), MAX_RESTORED_PAGES),
      returnFocus: isBoolean(parsed.returnFocus) ? parsed.returnFocus : false,
    }
  } catch {
    return null
  }
}

export function writeStoredState(state: StoredPanelState, userId: LibraryPanelScope): void {
  try {
    sessionStorage.setItem(libraryPanelStorageKey(userId), JSON.stringify(state))
  } catch {
    // Storage may be unavailable (private mode); restoration is best-effort.
  }
}
