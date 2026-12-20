import type { ThreadListItem } from '../../types'

type SeriesMetadata = NonNullable<ThreadListItem['series_metadata']>
type Publication = NonNullable<SeriesMetadata['publication']>
type NextIssue = NonNullable<Publication['next_issue']>

type SeriesMetadataPartKey =
  | 'year'
  | 'volume'
  | 'publisher'
  | 'publication'
  | 'next_issue'

interface SeriesMetadataPart {
  key: SeriesMetadataPartKey
  label: string
  known: boolean
}

/**
 * Exact next-issue copy. An on-sale day is the primary fact; a known FOC day is
 * shown only when the on-sale day is unknown, and a bare issue number never
 * invents either date.
 */
export function nextIssueLabel(next: NextIssue): string {
  if (next.store_date) {
    return `Next #${next.issue_number} on sale ${next.store_date}`
  }
  if (next.foc_date) {
    return `Next #${next.issue_number} · FOC ${next.foc_date}`
  }
  return `Next #${next.issue_number}`
}

/**
 * Build the secondary metadata parts shown under a Queue row title.
 *
 * Verified values render as ordinary muted metadata. A missing year or volume
 * renders a compact truthful fallback so partially mapped series explain what
 * is not known instead of silently omitting a field (#3605). Publisher is
 * omitted when unknown; the issue defines fallback copy only for year/volume.
 *
 * Publication status (#7404) comes after the identity fields. `probably_*`
 * labels name the ComicVine release-gap derivation instead of claiming a
 * provider status, and the next solicited issue is shown only when Metron
 * actually supplied one.
 */
export function seriesMetadataParts(metadata: SeriesMetadata): SeriesMetadataPart[] {
  const publication = metadata.publication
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
    ...(publication != null
      ? [
          {
            key: 'publication' as const,
            label: publication.label,
            known: publication.status !== 'unknown',
          },
        ]
      : []),
    ...(publication?.next_issue != null
      ? [
          {
            key: 'next_issue' as const,
            label: nextIssueLabel(publication.next_issue),
            known: true,
          },
        ]
      : []),
  ]
}
