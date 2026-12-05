/**
 * Turn an owned thread title into a ComicVine volume search phrase.
 *
 * CBL adoption names carry display decorations that are not part of the series
 * identity: a `CBL: ` source prefix, a launch-year suffix, and `(run N)` for a
 * same-year collision. Searching with those left intact can hide the correct
 * volume and made the mismatch look like a provider failure (#6259).
 */
export function seriesSearchTitle(title: string): string {
  return title
    .replace(/^\s*CBL:\s*/i, '')
    .replace(/\s*\(run\s+\d+\)\s*$/i, '')
    .replace(/\((\d{4}(-\d{4})?)\)/g, '')
    .trim()
}
