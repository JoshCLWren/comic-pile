import type { BoundaryEditorTarget } from '../services/api-reading-boundaries'
import { threadIssueRoutePath } from './threadRoutes'

/**
 * Translate server-owned rule descriptors into the current editor routes.
 *
 * Canonical home for the deep links used by both the reading-boundary
 * explanation and the cross-surface recovery actions (#4657), so a reader
 * always reaches the same existing editor for the same rule.
 */
export function readingBoundaryEditorHref(editor: BoundaryEditorTarget): string | null {
  if (editor.kind === 'reading_list' && editor.list_id) return `/reading-lists/${editor.list_id}`
  if (editor.kind === 'prerequisite' && editor.thread_id) return `/thread/${editor.thread_id}?prerequisites=1`
  if (editor.thread_id) return threadIssueRoutePath(editor.thread_id, editor.issue_id)
  return null
}
