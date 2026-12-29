/**
 * Normalize a typed tag name the same way the API's stored `normalized_name`
 * key does (issue #4182): trim the ends, collapse internal whitespace runs,
 * and lowercase. The duplicate warning, the draft-identity guard, and the
 * create-continuation check all compare through this one helper so a name
 * typed with different internal spacing still means the same tag.
 */
export function normalizeTagName(name: string): string {
  return name.trim().replace(/\s+/g, ' ').toLowerCase()
}
