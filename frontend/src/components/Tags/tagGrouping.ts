/**
 * Namespace-aware display grouping for tag chips (#7540).
 *
 * Tags are stored as free-form names, so a tag imported from a comic
 * database can read `character:Ben Urich` or `team:Defenders`. The stored
 * name is the identity and never changes here: this module only decides how
 * one name is shown in a grouped chip list.
 *
 * Only the first `:` separates a namespace; everything after it stays in the
 * label, so `character:Spider-Man: 2099` keeps its subtitle. Recognized
 * character/team namespaces lose their prefix (the heading already carries
 * the category). Every other name keeps its stored spelling under one
 * catch-all heading, because stripping an unknown namespace could destroy
 * meaning (`physical:floppy`, `creator:writer:Ann Nocenti`).
 */

export interface TagNameDescription {
  /** Stable group key, independent of the heading copy. */
  groupKey: string
  /** Reader-facing heading for the group. */
  heading: string
  /** Reader-facing chip text. */
  displayName: string
}

export interface TagNameParts {
  /** Namespace before the first `:`, lowercased, or null when there is no usable split. */
  namespace: string | null
  /** Remaining chip text after the namespace. */
  label: string
}

interface KnownGroup {
  groupKey: string
  heading: string
}

const CHARACTER_GROUP: KnownGroup = { groupKey: 'characters', heading: 'Characters' }
const TEAM_GROUP: KnownGroup = { groupKey: 'teams', heading: 'Teams' }
const OTHER_GROUP: KnownGroup = { groupKey: 'other', heading: 'Other tags' }

/**
 * Namespaces that render as their own category. Aliases cover the singular
 * and plural spellings a person may have typed by hand.
 */
const KNOWN_NAMESPACES = {
  character: CHARACTER_GROUP,
  characters: CHARACTER_GROUP,
  team: TEAM_GROUP,
  teams: TEAM_GROUP,
} satisfies Record<string, KnownGroup>

function isKnownNamespace(namespace: string): namespace is keyof typeof KNOWN_NAMESPACES {
  return Object.hasOwn(KNOWN_NAMESPACES, namespace)
}

/** Group order on screen: the two named categories first, then everything else. */
export const TAG_GROUP_ORDER = ['characters', 'teams', 'other'] as const

/** Split a stored tag name into its first namespace and the remaining label. */
export function splitTagName(name: string): TagNameParts {
  const separator = name.indexOf(':')
  if (separator <= 0) return { namespace: null, label: name }
  const namespace = name.slice(0, separator).trim().toLowerCase()
  const label = name.slice(separator + 1).trim()
  // `:name` or `namespace:` carries no usable split; keep the stored name.
  if (!namespace || !label) return { namespace: null, label: name }
  return { namespace, label }
}

/**
 * Describe one stored tag name for a grouped chip list.
 *
 * Character and team tags become prefix-free under their own heading. All
 * other tags keep their stored name under "Other tags".
 */
export function describeTagName(name: string): TagNameDescription {
  const { namespace, label } = splitTagName(name)
  const known =
    namespace !== null && isKnownNamespace(namespace) ? KNOWN_NAMESPACES[namespace] : undefined
  if (known) {
    return { ...known, displayName: label }
  }
  return { ...OTHER_GROUP, displayName: name }
}
