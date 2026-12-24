import { useCallback, useMemo } from 'react'
import { useNavigate } from 'react-router-dom'
import { useToast } from '../../contexts/useToast'
import { invalidateAfterRecoveryUndo } from '../../query/recoveryCacheEffects'
import { queryClient } from '../../query/queryClient'
import { issuesApi } from '../../services/api-issues'
import { getApiErrorDetail } from '../../utils/apiError'
import { useCompletedThreads } from '../../hooks/useCompletedThreads'
import { useExcludedThreads } from '../../hooks/useQueue'
import { collectAllPages, MAX_ISSUE_COLLECTION_PAGES } from '../../pagination/collectAllPages'
import type { QueueBrowseFilter, ThreadListItem } from '../../types'

export interface CompletedSeriesMatch {
  id: number
  title: string
  status: 'completed'
}

export interface ExcludedSeriesMatch {
  id: number
  title: string
  status: 'excluded'
}

export interface QueueCompletedSearchResult {
  isSearching: boolean
  completedMatches: CompletedSeriesMatch[]
  excludedMatches: ExcludedSeriesMatch[]
  handleRestoreCompletedSeries: (threadId: number) => Promise<void>
  openCompletedSeries: (id: number) => void
  openExcludedSeries: (id: number) => void
}

export function useQueueCompletedSearch(
  searchQuery: string,
  browseFilter: QueueBrowseFilter = 'all',
  shelvesEnabled = true,
  /** Removed rows already read by the Queue page header (#7726). */
  excludedThreadsOverride?: ThreadListItem[],
): QueueCompletedSearchResult {
  const { showToast } = useToast()
  const navigate = useNavigate()
  const isSearching = searchQuery.trim() !== ''
  const normalizedSearch = searchQuery.trim().toLowerCase()
  const completed = useCompletedThreads(shelvesEnabled)
  const excludedQuery = useExcludedThreads(shelvesEnabled && excludedThreadsOverride === undefined)
  const excludedThreads = excludedThreadsOverride ?? excludedQuery.threads
  const isFiltering = browseFilter !== 'all'

  const matchesBrowse = useCallback(
    (thread: ThreadListItem) => {
      if (browseFilter === 'unmapped') {
        return (thread.maintenance?.unmapped_issue_count ?? 0) > 0
      }
      if (browseFilter === 'missing_cover') {
        return (thread.maintenance?.missing_cover_issue_count ?? 0) > 0
      }
      if (browseFilter === 'upcoming') {
        return (thread.upcoming?.issue_count ?? 0) > 0
      }
      // Completed and removed series are off the active queue, so they are
      // neither Blocked nor Ready to read (#7828).
      if (browseFilter === 'blocked' || browseFilter === 'ready') {
        return false
      }
      return true
    },
    [browseFilter],
  )
  const matchesTitle = useCallback(
    (thread: ThreadListItem) =>
      !isSearching || thread.title.toLowerCase().includes(normalizedSearch),
    [isSearching, normalizedSearch],
  )

  const completedMatches = useMemo(
    () =>
      isSearching || isFiltering
        ? (completed.threads ?? [])
            .filter((t) => matchesTitle(t) && matchesBrowse(t))
            .map((t) => ({ id: t.id, title: t.title, status: 'completed' as const }))
        : [],
    [completed.threads, isFiltering, isSearching, matchesBrowse, matchesTitle],
  )
  const excludedMatches = useMemo(
    () =>
      isSearching || isFiltering
        ? (excludedThreads ?? [])
            .filter((t) => matchesTitle(t) && matchesBrowse(t))
            .map((t) => ({ id: t.id, title: t.title, status: 'excluded' as const }))
        : [],
    [excludedThreads, isFiltering, isSearching, matchesBrowse, matchesTitle],
  )

  const handleRestoreCompletedSeries = useCallback(async (threadId: number) => {
    try {
      const collected = await collectAllPages({
        fetchPage: (token) => issuesApi.list(threadId, {
          status: 'read', page_size: 100, page_token: token ?? undefined,
        }),
        selectItems: (page) => page.issues.map((issue) => issue.id),
        selectNextToken: (page) => page.next_page_token || null,
        maxPages: MAX_ISSUE_COLLECTION_PAGES,
      })
      if (collected.stopReason === 'max-pages') {
        throw new Error('Unable to load every read issue for this series.')
      }
      const allIssues = collected.items
      if (allIssues.length === 0) {
        showToast('No read issues to restore', 'info')
        return
      }
      await issuesApi.bulkMarkUnread(allIssues)
      // Restoring read issues is an undo of committed progress: reconcile
      // Queue, Roll, History and list readers in one shared pass and announce
      // it to other tabs instead of leaving their caches stale (#6159).
      await invalidateAfterRecoveryUndo(queryClient)
      showToast('Restored series issues to unread', 'success')
    } catch (e) {
      showToast(`Failed to restore unread: ${getApiErrorDetail(e)}`, 'error')
    }
  }, [showToast])

  const openCompletedSeries = useCallback((id: number) => navigate(`/thread/${id}`), [navigate])
  const openExcludedSeries = useCallback((id: number) => navigate(`/thread/${id}`), [navigate])

  return {
    isSearching,
    completedMatches,
    excludedMatches,
    handleRestoreCompletedSeries,
    openCompletedSeries,
    openExcludedSeries,
  }
}
