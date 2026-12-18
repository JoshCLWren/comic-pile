import type { CBLAdoptionPreview } from '../services/api-cbl-sources'
import { displayCblRepository, displayCblSourcePath } from '../utils/cblSourceDisplay'

interface CblSourceHeadingProps {
  title: string
  preview: CBLAdoptionPreview | null
  ownedListId: number | null
  ownedListName: string | null
  choicesRestored: boolean
}

/** Derive one compact scope line from the preview's real entries only. */
function sourceScopeLabel(preview: CBLAdoptionPreview): string {
  const seriesGroups = new Set(
    preview.entries
      .map((entry) => entry.series_group_id.trim() || entry.series_name.trim())
      .filter((group) => group.length > 0),
  )
  const years = preview.entries
    .map((entry) => entry.publication_year ?? entry.volume_year)
    .filter((year): year is number => year != null && Number.isInteger(year) && year > 0)
  const parts = [`${preview.total_positions} ${preview.total_positions === 1 ? 'comic' : 'comics'}`]
  if (seriesGroups.size > 0) parts.push(`${seriesGroups.size} series`)
  if (years.length > 0) {
    const first = Math.min(...years)
    const last = Math.max(...years)
    parts.push(first === last ? String(first) : `${first}–${last}`)
  }
  return parts.join(' · ')
}

/** Source identity and the committed owned-list link shown above the preview. */
export function CblSourceHeading({
  title,
  preview,
  ownedListId,
  ownedListName,
  choicesRestored,
}: CblSourceHeadingProps) {
  const linkedListName = ownedListName?.trim()
  // Never repeat the source title as the linked-list name in the same heading block.
  const distinctListName = linkedListName && linkedListName !== title.trim() ? linkedListName : null
  return (
    <>
      <div>
        <h2 id="cbl-preview-heading" className="text-base font-black text-[var(--theme-text-primary)]">
          {title}
        </h2>
        {preview && (
          <p data-testid="cbl-source-meta" className="mt-1 text-xs text-[var(--theme-text-muted)]">
            {sourceScopeLabel(preview)}
          </p>
        )}
        {preview && (
          <details className="mt-2">
            <summary className="cursor-pointer text-xs font-bold text-[var(--theme-text-muted)]">
              Source details
            </summary>
            <div className="mt-2 space-y-1 text-xs text-[var(--theme-text-dim)]">
              {displayCblSourcePath(preview.source.source_path) && (
                <p>{displayCblSourcePath(preview.source.source_path)}</p>
              )}
              {displayCblRepository(preview.source.source_repository) && (
                <p>{displayCblRepository(preview.source.source_repository)}</p>
              )}
              <p>Revision {preview.source.revision_sha.slice(0, 8)}</p>
            </div>
          </details>
        )}
      </div>

      {ownedListId !== null && (
        <p
          data-testid="cbl-owned-list"
          role="status"
          className="rounded-lg border border-[var(--theme-border)] px-3 py-2 text-xs text-[var(--theme-text-muted)]"
        >
          <span className="font-bold text-[var(--theme-text-primary)]">Previously added.</span>{' '}
          {distinctListName
            ? `Linked to your Reading List “${distinctListName}”.`
            : 'Linked to your Reading List.'}{' '}
          Your saved customize choices
          {choicesRestored ? ' were restored' : ' will be restored'} from that list.
        </p>
      )}
    </>
  )
}
