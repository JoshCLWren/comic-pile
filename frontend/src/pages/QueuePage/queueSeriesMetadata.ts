import type { ThreadListItem } from '../../types'

type SeriesMetadata = NonNullable<ThreadListItem['series_metadata']>

interface SeriesMetadataPart {
  key: 'year' | 'volume' | 'publisher'
  label: string
  known: boolean
}

/**
 * Build the secondary metadata parts shown under a Queue row title.
 *
 * Verified values render as ordinary muted metadata. A missing year or volume
 * renders a compact truthful fallback so partially mapped series explain what
 * is not known instead of silently omitting a field (#3605). Publisher is
 * omitted when unknown; the issue defines fallback copy only for year/volume.
 */
export function seriesMetadataParts(metadata: SeriesMetadata): SeriesMetadataPart[] {
  return [
    {
      key: 'year',
      label: metadata.year != null ? String(metadata.year) : 'Year unknown',
      known: metadata.year != null,
    },
    {
      key: 'volume',
      label: metadata.volume ?? 'Volume unknown',
      known: metadata.volume != null,
    },
    ...(metadata.publisher != null
      ? [{ key: 'publisher' as const, label: metadata.publisher, known: true }]
      : []),
  ]
}
