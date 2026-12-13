import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import Modal from './Modal'
import { readingAbandonmentsApi } from '../services/api-reading-abandonments'
import type { ReadingAbandonmentPreview } from '../services/api-reading-abandonments'
import { invalidateAfterStopReading } from '../query/cacheEffects'
import { queryKeys } from '../query/queryKeys'
import { getApiErrorDetail } from '../utils/apiError'

/**
 * The one discoverable stop-reading action (#6746).
 *
 * `series` stops a single exact publishing series from any actionable card
 * (Queue, Roll, Thread, Reading List, shared detail) while other titles
 * continue in order, through the canonical #6744 stop-reading-series
 * operation. `whole_list` abandons the remaining personal Reading List and
 * `branch` abandons everything from a selected anchor issue onward through
 * the canonical #6745 abandonment operations, whose server preview names
 * the affected series, unread counts and shared commitments. The
 * confirmation is one compact summary — never a per-issue dump and never
 * client-invented graph logic. Commit submits exactly once; cancel and
 * failure preserve the current position and the open dialog.
 */
export type StopReadingActionProps =
  | { intent: 'series'; threadId: number; title: string; className?: string }
  | { intent: 'whole_list'; listId: number; listName: string; className?: string }
  | {
      intent: 'branch'
      listId: number
      listName: string
      anchorIssueId: number
      anchorLabel: string
      className?: string
    }

type RestoreTarget =
  | { kind: 'series'; threadId: number }
  | { kind: 'abandonment'; listId: number; operationId: number }

interface SuccessState {
  message: string
  restore: RestoreTarget | null
}

function plural(count: number, singular: string, pluralForm: string): string {
  return count === 1 ? singular : pluralForm
}

export default function StopReadingAction(props: StopReadingActionProps) {
  const queryClient = useQueryClient()
  const [open, setOpen] = useState(false)
  const [success, setSuccess] = useState<SuccessState | null>(null)

  const isSeries = props.intent === 'series'
  const seriesTitle = props.intent === 'series' ? props.title : null
  const seriesThreadId = props.intent === 'series' ? props.threadId : null
  const listId = props.intent === 'series' ? null : props.listId
  const mode = props.intent === 'series' ? null : props.intent
  const anchorIssueId = props.intent === 'branch' ? props.anchorIssueId : undefined
  const subjectLabel = isSeries
    ? props.title
    : props.intent === 'whole_list'
      ? props.listName
      : `${props.anchorLabel} onward in ${props.listName}`
  const triggerLabel = isSeries
    ? 'Stop reading'
    : props.intent === 'whole_list'
      ? 'Abandon remaining list'
      : 'Abandon downstream branch'
  const dialogTitle = isSeries
    ? `Stop reading ${props.title}?`
    : props.intent === 'whole_list'
      ? 'Abandon the remaining list?'
      : 'Abandon downstream branch?'

  const previewQuery = useQuery({
    queryKey: queryKeys.readingAbandonments.preview({
      mode: props.intent,
      listId: listId ?? 0,
      anchorIssueId,
    }),
    queryFn: () => {
      if (listId == null || mode == null) {
        // Unreachable: the query is disabled for the series intent.
        throw new Error('Abandonment preview needs a Reading List')
      }
      return readingAbandonmentsApi.previewAbandonment(listId, {
        mode,
        anchor_issue_id: anchorIssueId,
      })
    },
    enabled: open && listId != null,
    staleTime: 0,
    retry: false,
  })
  const preview: ReadingAbandonmentPreview | undefined = previewQuery.data
  const nothingToStop = !isSeries && preview != null && preview.unread_issue_count === 0
  // Mixed/shared scope named by the server preview: some series stop only
  // here while shared commitments stay protected. The confirm action then
  // offers that exact choice instead of the generic trigger label.
  const mixedOrSharedScope =
    preview != null && (preview.issue_scoped_count > 0 || preview.protected_series_count > 0)
  const confirmLabel = mixedOrSharedScope ? 'Stop in this list only' : triggerLabel

  const commitMutation = useMutation({
    mutationFn: async () => {
      if (seriesThreadId != null) {
        return {
          kind: 'series' as const,
          result: await readingAbandonmentsApi.stopReadingSeries(seriesThreadId),
        }
      }
      if (listId == null || mode == null || !preview || nothingToStop) {
        throw new Error('Nothing to stop — review the summary again.')
      }
      return {
        kind: 'abandonment' as const,
        result: await readingAbandonmentsApi.commitAbandonment(listId, {
          mode,
          anchor_issue_id: anchorIssueId,
          expected_scope_hash: preview.scope_hash,
        }),
      }
    },
    onSuccess: async (outcome) => {
      setOpen(false)
      if (outcome.kind === 'series') {
        const result = outcome.result
        const unread = result.abandoned_issue_ids.length
        setSuccess(
          result.already_stopped && unread === 0
            ? {
                message: `Already stopped — no unread issues remain to stop for ${subjectLabel}.`,
                restore: null,
              }
            : {
                message: `Stopped reading ${seriesTitle ?? subjectLabel}. ${unread} unread ${plural(unread, 'issue', 'issues')} left your Queue and Roll pool; other series stay in order and your history and ratings are untouched.`,
                restore:
                  result.excluded_thread_ids.length > 0
                    ? { kind: 'series', threadId: result.thread_id }
                    : null,
              },
        )
      } else {
        const result = outcome.result
        const unread = result.excluded_issue_ids.length
        const series = result.excluded_thread_ids.length
        setSuccess({
          message:
            props.intent === 'whole_list'
              ? `Abandoned the remaining ${props.listName}. ${series} ${plural(series, 'series', 'series')} and ${unread} unread ${plural(unread, 'issue', 'issues')} stopped; other lists and your history are untouched.`
              : `Abandoned the downstream branch in ${props.intent === 'branch' ? props.listName : ''}. ${unread} unread ${plural(unread, 'issue', 'issues')} stopped; everything before ${props.intent === 'branch' ? props.anchorLabel : ''} stays as it was.`,
          restore:
            result.status === 'committed'
              ? { kind: 'abandonment', listId: result.list_id, operationId: result.id }
              : null,
        })
      }
      await invalidateAfterStopReading(queryClient)
    },
    onError: () => {
      // A rejected commit may mean the scope changed under the cached
      // preview, leaving its scope_hash exactly what the server refused.
      // Refetch the preview so the summary and expected_scope_hash are
      // fresh before any retry; canConfirm stays false while the preview
      // query is fetching (and while it is in error without fresh data).
      if (!isSeries) void previewQuery.refetch()
    },
  })

  const restoreMutation = useMutation({
    mutationFn: async (target: RestoreTarget) => {
      if (target.kind === 'series') {
        await readingAbandonmentsApi.resumeReadingSeries(target.threadId)
      } else {
        await readingAbandonmentsApi.restoreAbandonment(target.listId, target.operationId)
      }
      return target
    },
    onSuccess: async (_result, target) => {
      setSuccess({
        message:
          target.kind === 'series'
            ? 'Restored. The series is back in your Queue; any personal list skips stay as they were.'
            : 'Restored. The abandoned list participation is back in your Queue and lists.',
        restore: null,
      })
      await invalidateAfterStopReading(queryClient)
    },
  })

  const openDialog = () => {
    commitMutation.reset()
    setOpen(true)
  }

  const confirm = () => {
    if (commitMutation.isPending || nothingToStop) return
    if (!isSeries && (preview == null || previewQuery.isFetching)) return
    commitMutation.mutate()
  }

  const otherListNames = (preview?.affected_personal_lists ?? [])
    .filter((list) => !list.is_source)
    .map((list) => list.name)
  const canConfirm =
    !commitMutation.isPending &&
    !nothingToStop &&
    (isSeries || (preview != null && !previewQuery.isFetching && !previewQuery.isError))

  return (
    <div className="min-w-0">
      <button
        type="button"
        onClick={openDialog}
        aria-label={isSeries ? `Stop reading ${props.title}` : triggerLabel}
        className={
          props.className
          ?? 'action-quiet inline-flex min-h-11 items-center rounded-xl px-3 text-sm font-bold'
        }
      >
        {triggerLabel}
      </button>
      {success && (
        <div
          role="status"
          data-testid="stop-reading-success"
          className="mt-2 flex flex-wrap items-center gap-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-text-muted)]"
        >
          <span>{success.message}</span>
          {success.restore != null && (
            <button
              type="button"
              onClick={() => {
                const target = success.restore
                if (target != null) restoreMutation.mutate(target)
              }}
              disabled={restoreMutation.isPending}
              className="font-bold text-[var(--theme-primary-action)] hover:underline disabled:opacity-50"
            >
              {restoreMutation.isPending ? 'Restoring…' : 'Restore'}
            </button>
          )}
          {restoreMutation.isError && (
            <span role="alert" className="w-full text-[var(--theme-error)]">
              {getApiErrorDetail(restoreMutation.error) || 'Could not restore — try again.'}
            </span>
          )}
        </div>
      )}

      <Modal
        isOpen={open}
        title={dialogTitle}
        onClose={() => !commitMutation.isPending && setOpen(false)}
        closeDisabled={commitMutation.isPending}
        data-testid="stop-reading-dialog"
      >
        <div className="space-y-3" data-testid="stop-reading-content">
          {isSeries && (
            <>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                Stop reading {props.title}?
              </p>
              <p className="text-sm text-[var(--theme-text-muted)]">
                Its unread issues will leave your Queue and Roll pool. Other series and their
                order stay as they are.
              </p>
              <p className="text-sm text-[var(--theme-text-muted)]">
                Read issues, ratings, and history stay untouched. Nothing is marked read, and
                you can restore this later.
              </p>
            </>
          )}
          {!isSeries && previewQuery.isPending && (
            <p className="text-sm text-[var(--theme-text-muted)]">Checking what will stop…</p>
          )}
          {!isSeries && previewQuery.isError && (
            <p role="alert" className="text-sm text-[var(--theme-error)]">
              Could not check what will stop.{' '}
              <button type="button" className="font-bold underline" onClick={() => void previewQuery.refetch()}>
                Try again
              </button>
            </p>
          )}
          {nothingToStop && (
            <p className="text-sm text-[var(--theme-text-muted)]">
              Already stopped — no unread issues remain to stop for {subjectLabel}. Your read
              history and ratings are untouched.
            </p>
          )}
          {preview && !nothingToStop && (
            <>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                {props.intent === 'whole_list'
                  ? `Abandon the remaining ${props.listName}?`
                  : `Abandon everything from ${props.intent === 'branch' ? props.anchorLabel : ''} onward in ${props.intent === 'branch' ? props.listName : ''}?`}
              </p>
              <p className="text-sm text-[var(--theme-text-muted)]">
                {preview.affected_series_count}{' '}
                {plural(preview.affected_series_count, 'series', 'series')} ·{' '}
                {preview.unread_issue_count} unread{' '}
                {plural(preview.unread_issue_count, 'issue', 'issues')} will stop. Other series
                and their order stay as they are.
              </p>
              {preview.issue_scoped_count > 0 && (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  Scope: {preview.whole_series_count}{' '}
                  {plural(preview.whole_series_count, 'series stops', 'series stop')} everywhere
                  (whole-series) · {preview.issue_scoped_count}{' '}
                  {plural(preview.issue_scoped_count, 'series stops', 'series stop')} only in
                  this list (issue-scoped).
                </p>
              )}
              {preview.protected_series_count > 0 ? (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  {preview.protected_series_count}{' '}
                  {plural(preview.protected_series_count, 'series is', 'series are')} also in
                  another active commitment
                  {otherListNames.length > 0 ? ` (${otherListNames.join(', ')})` : ''}.
                  Those stay protected — shared series keep reading there; only this list stops.
                  {preview.protected_issue_count > 0 && (
                    <>
                      {' '}
                      {preview.protected_issue_count} unread{' '}
                      {plural(preview.protected_issue_count, 'issue in', 'issues in')} those
                      series stay protected there.
                    </>
                  )}{' '}
                  Choose “Stop in this list only” to proceed here while shared commitments keep
                  reading, or Cancel to change nothing.
                </p>
              ) : otherListNames.length > 0 ? (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  Also in {otherListNames.join(', ')} — those lists stay; this series will be
                  skipped there too.
                </p>
              ) : null}
              <p className="text-sm text-[var(--theme-text-muted)]">
                Read issues, ratings, and history stay untouched. Nothing is marked read, and
                you can restore this later.
              </p>
            </>
          )}
          {commitMutation.isError && (
            <p role="alert" className="text-sm text-[var(--theme-error)]">
              {getApiErrorDetail(commitMutation.error) ||
                'Could not stop reading — nothing changed. Try again.'}
            </p>
          )}
          <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
            <button
              type="button"
              onClick={() => setOpen(false)}
              disabled={commitMutation.isPending}
              className="action-quiet min-h-11 rounded-lg px-4 py-2 text-sm font-bold sm:min-h-9"
            >
              Cancel
            </button>
            {!nothingToStop && (
              <button
                type="button"
                onClick={confirm}
                disabled={!canConfirm}
                data-testid="confirm-stop-reading"
                className="min-h-11 rounded-lg bg-[var(--theme-primary-action)] px-4 py-2 text-sm font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-50 sm:min-h-9"
              >
                {commitMutation.isPending ? 'Stopping…' : confirmLabel}
              </button>
            )}
          </div>
        </div>
      </Modal>
    </div>
  )
}
