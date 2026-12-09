import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { threadsApi } from '../../services/api-threads'
import {
  COLLECT_ALL_DEFAULT_MAX_PAGES,
  collectAllPages,
} from '../../pagination/collectAllPages'
import type { ThreadListItem } from '../../types'
import type { RollPageState, RollPageStateSetters } from './useRollPageState'

interface UseRollModalsParams {
  state: RollPageState & RollPageStateSetters
  /**
   * The cookie-derived snoozed series (title + id) used to resolve a manual
   * pick. The bootstrap snapshot no longer carries snoozed rows, so a snoozed
   * choice must resolve against this query-backed list, not a stale bootstrap.
   */
  snoozedThreads?: ReadonlyArray<{ id: number; title: string }>
  setRestoreAction: (action: () => void) => void
  clearRestoreAction: () => void
}

/**
 * Owns Roll modal coordination: the manual-override picker (loaded lazily
 * only after the modal opens), the die selector, the thread action sheet, and
 * the migration dialogs. It also restores the currently open modal after a bug
 * report so the user returns to the exact interaction they left.
 */
export function useRollModals({
  state,
  snoozedThreads,
  setRestoreAction,
  clearRestoreAction,
}: UseRollModalsParams) {
  const {
    isOverrideOpen,
    setIsOverrideOpen,
    overrideThreadId,
    setOverrideThreadId,
    setOverrideErrorMessage,
    showSimpleMigration,
    setShowSimpleMigration,
    showMigrationDialog,
    setShowMigrationDialog,
    threadToMigrate,
    isActionSheetOpen,
    selectedThread,
    setIsActionSheetOpen,
    isDirectReadOpen,
    setIsDirectReadOpen,
    setSelectedThread,
    isShuffleOpen,
    setIsShuffleOpen,
  } = state

  const [overrideThreads, setOverrideThreads] = useState<ThreadListItem[] | null>(null)

  useEffect(() => {
    if (!isOverrideOpen || overrideThreads) return

    let cancelled = false
    async function loadAllOverrideThreads() {
      const firstPage = await threadsApi.list({ page_size: 200 }, undefined)
      const total = firstPage.filtered_count ?? firstPage.active_count
      const maxPages = Math.max(
        COLLECT_ALL_DEFAULT_MAX_PAGES,
        Math.ceil((total ?? 0) / 200),
      )
      const collected = await collectAllPages({
        fetchPage: async (token) => token === null
          ? firstPage
          : threadsApi.list({ page_size: 200 }, token),
        selectItems: (page) => page.threads,
        selectNextToken: (page) => page.next_page_token || null,
        maxPages,
      })
      if (collected.stopReason === 'max-pages') {
        throw new Error('Unable to load the complete override thread list.')
      }

      if (!cancelled) {
        // Keep the full thread projection: RollModal filters choices, and
        // snoozed options also need the canonical series cover from this batch.
        setOverrideThreads(collected.items)
      }
    }

    loadAllOverrideThreads().catch(() => {
      if (!cancelled) setOverrideThreads([])
    })

    return () => {
      cancelled = true
    }
  }, [isOverrideOpen, overrideThreads])

  useEffect(() => {
    if (showSimpleMigration) {
      setRestoreAction(() => {
        setShowSimpleMigration(true)
      })
      return
    }
    if (showMigrationDialog && threadToMigrate) {
      setRestoreAction(() => {
        setShowMigrationDialog(true)
      })
      return
    }
    if (isOverrideOpen) {
      setRestoreAction(() => {
        setIsOverrideOpen(true)
      })
      return
    }
    if (isDirectReadOpen && selectedThread) {
      setRestoreAction(() => setIsDirectReadOpen(true))
      return
    }
    if (isActionSheetOpen && selectedThread) {
      setRestoreAction(() => {
        setIsActionSheetOpen(true)
      })
      return
    }
    if (isShuffleOpen) {
      setRestoreAction(() => {
        setIsShuffleOpen(true)
      })
      return
    }
    clearRestoreAction()
  }, [
    clearRestoreAction,
    isActionSheetOpen,
    isDirectReadOpen,
    isOverrideOpen,
    isShuffleOpen,
    selectedThread,
    setIsActionSheetOpen,
    setIsDirectReadOpen,
    setIsOverrideOpen,
    setIsShuffleOpen,
    setRestoreAction,
    setShowMigrationDialog,
    setShowSimpleMigration,
    showMigrationDialog,
    showSimpleMigration,
    threadToMigrate,
  ])

  function handleOverrideSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    // A manual series choice opens the same unified candidate inspection
    // surface as a die face, not an automatic Roll override and not a second
    // dialog. No persistent state changes on this path before an explicit
    // action is chosen. The picker also displays owner-scoped snoozed entries;
    // resolve those even when the paginated list read failed.
    const selected = overrideThreads?.find((thread) => String(thread.id) === overrideThreadId)
      ?? snoozedThreads?.find((thread) => String(thread.id) === overrideThreadId)
    if (!selected) {
      setOverrideErrorMessage('Choose an owned series first.')
      return
    }
    // Override rows carry issue identity; the snoozed fallback only carries a
    // title, so those fields stay null rather than fabricated.
    const selectedIssue = selected as {
      issue_id?: number | null
      next_unread_issue_number?: string | null
      issue_number?: string | null
    }
    const issueId = selectedIssue.issue_id ?? null
    const issueNumber = selectedIssue.next_unread_issue_number ?? selectedIssue.issue_number ?? null
    setSelectedThread({
      id: selected.id,
      title: selected.title,
      issue_id: issueId ?? null,
      issue_number: issueNumber ?? null,
    })
    setIsOverrideOpen(false)
    setOverrideThreadId('')
    setOverrideErrorMessage('')
    setIsActionSheetOpen(true)
  }

  function openOverrideModal() {
    setOverrideThreads(null)
    setIsOverrideOpen(true)
  }

  function closeOverrideModal() {
    setIsOverrideOpen(false)
    setOverrideErrorMessage('')
  }

  return { overrideThreads, handleOverrideSubmit, openOverrideModal, closeOverrideModal }
}
