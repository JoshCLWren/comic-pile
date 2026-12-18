import type {
  CBLAdoptionPreview,
  CBLAdoptionPreviewEntry,
  CBLSourceEntryDetail,
} from '../services/api-cbl-sources'

/** Real catalog scope derived from a source preview's entries only. */
export interface CblSourceScope {
  comics: number
  seriesCount: number
  firstYear: number | null
  lastYear: number | null
  years: string | null
}

/** Reader participation in one shared source, derived from the preview. */
export interface CblSourceParticipation {
  totalPositions: number
  ownedCount: number
  readCount: number
}

/**
 * Read the publication year a source entry declares, if it is a real year.
 *
 * @param entry - Preview or detail entry from a shared CBL source.
 * @returns The publication or volume year, or null when none is declared.
 */
export function cblEntryYear(
  entry: Pick<CBLAdoptionPreviewEntry, 'volume_year' | 'publication_year'>
    | Pick<CBLSourceEntryDetail, 'volume_year' | 'publication_year'>,
): number | null {
  const year = entry.publication_year ?? entry.volume_year
  return year != null && Number.isInteger(year) && year > 0 ? year : null
}

/**
 * Derive comic count, distinct series and publication year span from a preview.
 *
 * @param preview - Fingerprinted preview containing every source entry.
 * @returns The real scope values; a facet with no supporting data stays null.
 */
export function cblSourceScope(preview: CBLAdoptionPreview): CblSourceScope {
  const seriesGroups = new Set(
    preview.entries
      .map((entry) => entry.series_group_id.trim() || entry.series_name.trim())
      .filter((group) => group.length > 0),
  )
  const years = preview.entries
    .map((entry) => cblEntryYear(entry))
    .filter((year): year is number => year != null)
  const firstYear = years.length > 0 ? Math.min(...years) : null
  const lastYear = years.length > 0 ? Math.max(...years) : null
  return {
    comics: preview.total_positions,
    seriesCount: seriesGroups.size,
    firstYear,
    lastYear,
    years:
      firstYear != null && lastYear != null
        ? firstYear === lastYear
          ? String(firstYear)
          : `${firstYear}–${lastYear}`
        : null,
  }
}

/**
 * Build the compact reader-facing scope line for a source heading.
 *
 * @param preview - Fingerprinted preview containing every source entry.
 * @returns A string such as `234 comics · 17 series · 2004–2013`.
 */
export function cblSourceScopeLabel(preview: CBLAdoptionPreview): string {
  const scope = cblSourceScope(preview)
  const parts = [`${scope.comics} ${scope.comics === 1 ? 'comic' : 'comics'}`]
  if (scope.seriesCount > 0) {
    parts.push(`${scope.seriesCount} series`)
  }
  if (scope.years != null) parts.push(scope.years)
  return parts.join(' · ')
}

/**
 * Count reader-owned positions and how many of those are already read.
 *
 * Only preview rows classified as an existing owned issue count as
 * participation; missing, ambiguous and excluded rows never do.
 *
 * @param preview - Fingerprinted preview containing every source entry.
 * @returns Real participation counts for the source.
 */
export function cblSourceParticipation(
  preview: CBLAdoptionPreview,
): CblSourceParticipation {
  const owned = preview.entries.filter((entry) => entry.adoption_class === 'existing')
  return {
    totalPositions: preview.total_positions,
    ownedCount: owned.length,
    readCount: owned.filter((entry) => entry.read_status === 'read').length,
  }
}
