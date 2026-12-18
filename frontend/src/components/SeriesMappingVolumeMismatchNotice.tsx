import { SERIES_MAPPING_VOLUME_IDENTITY_MISMATCH_BASIS } from '../services/api-series-mapping'

/**
 * A volume whose title disagrees with the owned thread still offers its
 * verified rows, but never pre-selects them (#6344). Say so, or the reader
 * meets an unexplained disabled approval (#6563).
 */
export default function SeriesMappingVolumeMismatchNotice({ basis }: { basis: string | null | undefined }) {
  if (basis !== SERIES_MAPPING_VOLUME_IDENTITY_MISMATCH_BASIS) {
    return null
  }
  return (
    <p
      role="alert"
      data-testid="queue-map-series-volume-mismatch"
      className="rounded-lg border border-[var(--theme-warning)]/40 bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-text-primary)]"
    >
      This ComicVine volume does not match this series, so nothing is selected
      for you. Check each row you want to map, or choose a different volume.
    </p>
  )
}
