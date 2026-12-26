import { useEffect, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import ConfirmDialog from './ConfirmDialog'
import { customCBLApi } from '../services/api-custom-cbl'
import { invalidateAfterAbandonment } from '../query/cacheEffects'
import { getApiErrorDetail } from '../utils/apiError'
import type { AbandonmentPreview, AbandonmentRequest, CustomCBLEntry } from '../services/api-custom-cbl'

interface AbandonmentDialogProps {
  isOpen: boolean
  /** Owned Reading List being abandoned. */
  listId: number
  listName: string
  /** `whole_list` abandons every unread series; `branch` starts at a selected anchor. */
  mode: 'whole_list' | 'branch'
  /** The list's entries, used to offer an anchor when abandoning a downstream branch. */
  entries: CustomCBLEntry[]
  onClose: () => void
  /** Fired after a successful abandonment commit, before the dialog closes. */
  onAbandoned?: (discarded: boolean) => void | Promise<void>
}

type DialogStage = 'anchor' | 'preview' | 'committing' | 'done'

/**
 * Compact confirmation for abandoning a Reading List, either in full or from a
 * selected downstream branch (#6746).
 *
 * The preview names the list, summarizes affected unread issues and series,
 * whether other lists are retained, and which shared commitments stay
 * protected by default. Submits exactly once through the canonical
 * abandonment API; cancel or failure preserves the reader's position.
 */
export default function AbandonmentDialog({
  isOpen,
  listId,
  listName,
  mode,
  entries,
  onClose,
  onAbandoned,
}: AbandonmentDialogProps) {
  const queryClient = useQueryClient()
  const [anchorIssueId, setAnchorIssueId] = useState<number | null>(null)
  const [preview, setPreview] = useState<AbandonmentPreview | null>(null)
  const [previewError, setPreviewError] = useState<string | null>(null)
  const [stage, setStage] = useState<DialogStage>('preview')
  const [commitError, setCommitError] = useState<string | null>(null)

  const unreadEntries = entries.filter((entry) => entry.status === 'unread' && !entry.skipped)

  const commit = useMutation({
    mutationFn: (payload: AbandonmentRequest) =>
      customCBLApi.commitAbandonment(listId, payload),
    onSuccess: async (result) => {
      const discarded = result == null
      setCommitError(null)
      await invalidateAfterAbandonment(queryClient, listId)
      setStage('done')
      // The commit is durable and idempotent: leave the confirmation instead
      // of exposing an enabled second submit for the same operation.
      try {
        await onAbandoned?.(discarded)
      } finally {
        onClose()
      }
    },
    onError: (reason: unknown) => {
      setCommitError(getApiErrorDetail(reason) || 'Could not abandon this list.')
      setStage('preview')
    },
  })

  const isPending = commit.isPending || stage === 'committing'

  // Fetch the exact preview whenever the scope (mode + anchor) is ready.
  useEffect(() => {
    if (!isOpen) return
    let cancelled = false
    const fetchPreview = async () => {
      setPreview(null)
      setPreviewError(null)
      const payload: AbandonmentRequest =
        mode === 'whole_list'
          ? { mode: 'whole_list' }
          : { mode: 'branch', anchor_issue_id: anchorIssueId ?? undefined }
      try {
        const result = await customCBLApi.previewAbandonment(listId, payload)
        if (!cancelled) setPreview(result)
      } catch (reason: unknown) {
        if (!cancelled) {
          setPreviewError(
            getApiErrorDetail(reason) || 'Could not preview this abandonment.',
          )
        }
      }
    }
    // whole_list needs no anchor; branch needs a chosen anchor.
    const ready = mode === 'whole_list' || anchorIssueId != null
    if (ready) void fetchPreview()
    return () => {
      cancelled = true
    }
  }, [isOpen, listId, mode, anchorIssueId])

  const hasPreview = preview != null
  const otherLists = preview?.affected_personal_lists.filter((list) => !list.is_source) ?? []
  const sharedCommitments = preview?.shared_commitments ?? []

  const chooseAnchor = (issueId: number) => {
    setAnchorIssueId(issueId)
  }

  const confirm = () => {
    if (!preview) return
    setStage('committing')
    void commit.mutate({
      mode: preview.mode,
      anchor_issue_id: preview.anchor_issue_id ?? undefined,
      expected_scope_hash: preview.scope_hash,
    })
  }

  if (!isOpen) return null

  const seriesLine =
    preview?.affected_series_count === 1
      ? '1 series'
      : `${preview?.affected_series_count ?? 0} series`
  const issueLine =
    preview?.unread_issue_count === 1
      ? '1 unread issue'
      : `${preview?.unread_issue_count ?? 0} unread issues`

  const isDiscard = preview?.discards_unstarted_adoption === true

  return (
    <ConfirmDialog
      isOpen={isOpen}
      title={isDiscard ? 'Remove unstarted list' : (mode === 'whole_list' ? 'Abandon remaining list' : 'Abandon downstream branch')}
      confirmLabel={isPending ? (isDiscard ? 'Removing…' : 'Abandoning…') : (isDiscard ? 'Remove' : 'Abandon')}
      cancelLabel="Cancel"
      isPending={isPending}
      error={commitError || previewError}
      onConfirm={confirm}
      onCancel={() => onClose()}
      data-testid="abandonment-dialog"
    >
      <div className="space-y-4">
        {stage === 'preview' && mode === 'branch' && unreadEntries.length > 0 && (
          <fieldset className="border border-[var(--theme-border)] rounded-xl p-3">
            <legend className="px-2 text-xs font-bold text-[var(--theme-text-muted)]">
              Select where abandonment starts
            </legend>
            <div className="mt-2 space-y-2">
              <p className="text-xs text-[var(--theme-text-muted)]">
                Abandon this entry and every later unread series in the list.
              </p>
              {unreadEntries.map((entry) => (
                <label
                  key={entry.issue_id}
                  className={`flex items-center gap-2 rounded-lg border px-3 py-2 text-sm ${anchorIssueId === entry.issue_id ? 'border-[var(--theme-continuity-accent)] bg-[var(--theme-bg-hover)] text-[var(--theme-continuity-accent)]' : 'border-[var(--theme-border)] text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]'}`}
                >
                  <input
                    type="radio"
                    name="abandon-anchor"
                    checked={anchorIssueId === entry.issue_id}
                    onChange={() => chooseAnchor(entry.issue_id)}
                    className="h-5 w-5 shrink-0"
                  />
                  <span>{entry.series_name} #{entry.issue_number}</span>
                </label>
              ))}
            </div>
          </fieldset>
        )}

        {mode === 'branch' && unreadEntries.length === 0 && (
          <p className="text-sm text-[var(--theme-text-muted)]">
            No unread entries remain in this list to anchor a downstream branch.
          </p>
        )}

        {hasPreview && (
          <div className="space-y-3">
            {isDiscard ? (
              <>
                <p className="text-sm text-[var(--theme-text-primary)]">
                  <strong>{listName}</strong> has not been started. Removing it will
                  take this unstarted adoption out of Following and clean up its
                  unused adoption data. Reading history is preserved.
                </p>
                <p className="text-sm text-[var(--theme-text-muted)]">
                  This removes <strong>{issueLine}</strong> across{' '}
                  <strong>{seriesLine}</strong> only when they were created for this
                  adoption and are still unused.
                </p>
              </>
            ) : (
              <p className="text-sm text-[var(--theme-text-primary)]">
                Abandoning <strong>{listName}</strong> will stop reading{' '}
                <strong>{seriesLine}</strong> and drop <strong>{issueLine}</strong>.
              </p>
            )}
            {!isDiscard && otherLists.length > 0 && (
              <p className="text-sm text-[var(--theme-text-muted)]">
                {otherLists.length} other list(s) keep these series{' '}
                {otherLists.map((list) => list.name).join(', ')}; shared commitments are
                protected by default.
              </p>
            )}
            {!isDiscard && !otherLists.length && (
              <p className="text-sm text-[var(--theme-text-muted)]">
                No other personal list shares these series; shared commitments are
                protected by default.
              </p>
            )}
            {sharedCommitments.length > 0 && (
              <p className="text-xs text-[var(--theme-text-muted)]">
                Protected commitments: {sharedCommitments.map((c) => c.name).join(', ')}.
              </p>
            )}
            {preview.reachable_issue_count > 0 && (
              <p className="text-xs text-[var(--theme-text-muted)]">
                {preview.reachable_issue_count} downstream issue(s) reachable through
                read-first links stay readable because they belong to another series or
                commitment.
              </p>
            )}
          </div>
        )}

        {!hasPreview && !previewError && mode === 'whole_list' && (
          <p className="text-sm text-[var(--theme-text-muted)]">Preparing the exact scope…</p>
        )}
        {!hasPreview && !previewError && mode === 'branch' && !anchorIssueId && (
          <p className="text-sm text-[var(--theme-text-muted)]">
            Select an anchor issue to preview the downstream branch.
          </p>
        )}
      </div>
    </ConfirmDialog>
  )
}
