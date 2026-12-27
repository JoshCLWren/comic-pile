import type { CBLSourceEntryDetail, CBLSourceListDetail } from '../../services/api-cbl-sources'
import { CBL_SOURCE_PAGE_SIZE } from '../../utils/cblSourcePaging'

/** Declared positions in the shared fixture source list. */
export const TOTAL_POSITIONS = 2210

/** One exact occurrence addressed by its own numeric Comic Vine ids. */
export function entryAt(position: number): CBLSourceEntryDetail {
  return {
    position,
    series_name: 'Ultimate Spider-Man',
    issue_number: String(position),
    volume_year: 2000,
    publication_year: 2000,
    comicvine_issue_id: `4000-${position}`,
    comicvine_volume_id: '4000-vol-1',
  }
}

/** One bounded page; `afterPosition` is an inclusive position lower bound. */
export function pageAt(afterPosition: number): CBLSourceListDetail {
  const start = afterPosition === 0 ? 1 : afterPosition
  const count = Math.max(0, Math.min(CBL_SOURCE_PAGE_SIZE, TOTAL_POSITIONS - start + 1))
  return {
    id: 7,
    name: 'Ultimate Reading Order',
    source_path: 'Marvel/Ultimate.cbl',
    source_repository: 'JoshCLWren/CBL-ReadingLists',
    source_ref: 'JoshCLWren/CBL-ReadingLists:Marvel/Ultimate.cbl',
    declared_issue_count: TOTAL_POSITIONS,
    content_hash: 'hash-1',
    revision_sha: 'abcdef1234567890',
    entries_total: TOTAL_POSITIONS,
    entries_offset: afterPosition,
    entries_limit: CBL_SOURCE_PAGE_SIZE,
    entries: Array.from({ length: count }, (_, index) => entryAt(start + index)),
  }
}
