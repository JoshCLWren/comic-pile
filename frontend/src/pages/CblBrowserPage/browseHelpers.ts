import axios from 'axios'
import type { CBLAdoptionPreviewEntry } from '../../services/api-cbl-sources'
import type { CblSeriesGroup } from '../../utils/cblAdoptionPlan'
import { adoptionErrorMessage as errorMessage } from '../../utils/cblAdoptionErrors'

/** Shown when a source list declares neither a readable title nor a usable path. */
export const FALLBACK_SOURCE_TITLE = 'Shared reading list'

/**
 * One catalog page. The API caps pages at 100; 50 keeps a folder's folders and
 * sources above the fold on a phone without hiding the total result count.
 */
export const PAGE_SIZE = 50

export interface CatalogErrorState {
  message: string
  recover: 'browse-root' | 'retry'
}

/** Translate a browse failure into reader-facing copy and a recovery action. */
export function catalogErrorState(error: Error): CatalogErrorState {
  if (axios.isAxiosError(error)) {
    const status = error.response?.status
    if (status === 404) {
      return {
        message: 'This folder is no longer in the shared reading lists catalog.',
        recover: 'browse-root',
      }
    }
    if (status === 400) {
      return {
        message: 'That folder path is not valid. Browse the shared reading lists from the top.',
        recover: 'browse-root',
      }
    }
    if (status === 503) {
      return {
        message: 'The shared reading lists catalog is temporarily unavailable. Try again in a moment.',
        recover: 'retry',
      }
    }
  }
  return {
    message: errorMessage(error, 'Unable to load the shared reading lists catalog.'),
    recover: 'retry',
  }
}

/** Count sources without inventing a plural. */
export function sourceCountLabel(count: number): string {
  return `${count} ${count === 1 ? 'source' : 'sources'}`
}

/** One step in a catalog folder trail, from the root to a folder. */
export interface FolderTrailStep {
  name: string
  path: string
}

/**
 * Derive the root-to-folder trail from the folder path in the browser URL.
 *
 * A catalog-wide search intentionally ignores folder scope and the server
 * answers with root breadcrumbs only. The URL still names the folder the reader
 * came from, so the page can keep that path visible and offer a way back.
 */
export function folderTrail(folder: string): FolderTrailStep[] {
  const trail: FolderTrailStep[] = [{ name: 'All shared reading lists', path: '' }]
  const segments: string[] = []
  for (const segment of folder.split('/')) {
    if (!segment) continue
    segments.push(segment)
    trail.push({ name: segment, path: segments.join('/') })
  }
  return trail
}

/** Build the in-app URL for one browse position, excluding any open preview. */
export function browseHref(folder: string, query: string, page: number, discover: boolean, includeMine = false, pageToken?: string): string {
  const params = new URLSearchParams()
  if (discover) params.set('view', 'discover')
  if (folder) params.set('folder', folder)
  if (query) params.set('q', query)
  if (includeMine) params.set('include', 'mine')
  if (page > 1) params.set('page', String(page))
  if (page > 1 && pageToken) params.set('token', pageToken)
  const search = params.toString()
  if (discover) return `/reading-lists?${search}`
  return search ? `/cbl-sources?${search}` : '/cbl-sources'
}

export function statusLabel(entry: CBLAdoptionPreviewEntry): string {
  switch (entry.adoption_decision) {
    case 'included_existing':
      if (entry.resolution_status === 'resolved_via_title_number_fallback') {
        return 'Already in ComicPile · matched by title'
      }
      return entry.read_status === 'read' ? 'Already in ComicPile · read' : 'Already in ComicPile'
    case 'would_create_missing':
      return 'Missing · will be added'
    case 'awaiting_opt_in':
      return 'Missing · choose whether to add'
    case 'excluded':
      return entry.adoption_class === 'ambiguous_unresolved' ? 'Skipped' : 'Excluded'
    case 'unresolved':
      return 'Needs resolution before commit'
    default:
      return 'Needs review'
  }
}

export function statusClass(entry: CBLAdoptionPreviewEntry): string {
  if (entry.adoption_decision === 'included_existing') return 'text-[var(--theme-success)]'
  if (entry.adoption_decision === 'would_create_missing') return 'text-[var(--theme-text-primary)]'
  if (entry.adoption_decision === 'unresolved') return 'text-[var(--theme-warning)]'
  return 'text-[var(--theme-text-muted)]'
}

/**
 * Describe how many of a volume's issues are currently included.
 *
 * @param group - The Comic Vine volume group shown in the checklist.
 * @returns A short reader-facing count.
 */
export function groupSelectionLabel(group: CblSeriesGroup): string {
  if (group.selectableEntries.length === 0) return 'Needs resolution'
  return `${group.selectedCount} of ${group.selectableEntries.length} selected`
}
