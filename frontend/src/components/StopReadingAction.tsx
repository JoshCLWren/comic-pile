import { useId, useState } from 'react'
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
 * continue in order. `whole_list` abandons the remaining personal Reading
 * List and `branch` abandons everything from a selected anchor issue
 * onward. The confirmation is driven entirely by the server preview: it
 * names the title or list, summarizes affected series and unread issues,
 * and states whether other lists are retained — never a per-issue dump and
 * never client-invented graph logic. Commit submits exactly once through
 * the canonical transactional API; cancel and failure preserve the current
 * position and every choice made in the dialog.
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

interface SuccessState {
  message: string
  operationId: number | null
}

function plural(count: number, singular: string, pluralForm: string): string {
  return count === 1 ? singular : pluralForm
}

export default function StopReadingAction(props: StopReadingActionProps) {
  const queryClient = useQueryClient()
  const choiceId = useId()
  const [open, setOpen] = useState(false)
  const [includeProtected, setIncludeProtected] = useState(false)
  const [success, setSuccess] = useState<SuccessState | null>(null)

  const isSeries = props.intent === 'series'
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
  const confirmLabel = isSeries
    ? 'Stop reading'
    : props.intent === 'whole_list'
      ? 'Abandon remaining list'
      : 'Abandon downstream branch'
  const dialogTitle = isSeries
    ? `Stop reading ${props.title}?`
    : props.intent === 'whole_list'
      ? 'Abandon the remaining list?'
      : 'Abandon downstream branch?'

  const scope = {
    mode: props.intent,
    threadId: isSeries ? props.threadId : undefined,
    listId: isSeries ? undefined : props.listId,
    anchorIssueId: props.intent === 'branch' ? props.anchorIssueId : undefined,
    includeProtectedSeries: includeProtected,
  }
  const previewQuery = useQuery({
    queryKey: queryKeys.readingAbandonments.preview(scope),
    queryFn: () =>
      readingAbandonmentsApi.preview({
        mode: props.intent,
        thread_id: isSeries ? props.threadId : undefined,
        list_id: isSeries ? undefined : props.listId,
        anchor_issue_id: props.intent === 'branch' ? props.anchorIssueId : undefined,
        include_protected_series: includeProtected,
      }),
    enabled: open,
    staleTime: 0,
    retry: false,
  })
  const preview: ReadingAbandonmentPreview | undefined = previewQuery.data
  const committing = previewQuery.isFetching

  const commitMutation = useMutation({
    mutationFn: async () => {
      if (!preview || preview.nothing_to_stop) {
        throw new Error('Nothing to stop — review the summary again.')
      }
      return readingAbandonmentsApi.commit({
        mode: props.intent,
        thread_id: isSeries ? props.threadId : undefined,
        list_id: isSeries ? undefined : props.listId,
        anchor_issue_id: props.intent === 'branch' ? props.anchorIssueId : undefined,
        include_protected_series: includeProtected,
        scope_hash: preview.scope_hash,
      })
    },
    onSuccess: async (result) => {
      await invalidateAfterStopReading(queryClient)
      setOpen(false)
      if (result.operation_id == null) {
        setSuccess({
          message: `Already stopped — no unread issues remain to stop for ${subjectLabel}.`,
          operationId: null,
        })
        return
      }
      const stopped = isSeries
        ? `Stopped reading ${props.title}. ${result.unread_issue_count} unread ${plural(result.unread_issue_count, 'issue', 'issues')} left your Queue and Roll pool; other series stay in order and your history and ratings are untouched.`
        : props.intent === 'whole_list'
          ? `Abandoned the remaining ${props.listName}. ${result.series_count} ${plural(result.series_count, 'series', 'series')} and ${result.unread_issue_count} unread ${plural(result.unread_issue_count, 'issue', 'issues')} stopped; other lists and your history are untouched.`
          : `Abandoned the downstream branch in ${props.listName}. ${result.unread_issue_count} unread ${plural(result.unread_issue_count, 'issue', 'issues')} stopped; everything before ${props.anchorLabel} stays as it was.`
      setSuccess({ message: stopped, operationId: result.operation_id })
    },
  })

  const restoreMutation = useMutation({
    mutationFn: (operationId: number) => readingAbandonmentsApi.restore(operationId),
    onSuccess: async () => {
      await invalidateAfterStopReading(queryClient)
      setSuccess({ message: 'Restored. The stopped series are back in your Queue and lists.', operationId: null })
    },
  })

  const openDialog = () => {
    setIncludeProtected(false)
    commitMutation.reset()
    setOpen(true)
  }

  const confirm = () => {
    if (commitMutation.isPending || !preview || preview.nothing_to_stop) return
    commitMutation.mutate()
  }

  const otherListNames = (preview?.affected_lists ?? [])
    .filter((list) => !list.is_source)
    .map((list) => list.name)
  // Once the reader opts into stopping shared series everywhere, keep the
  // choice visible (the re-preview then reports no protected series left);
  // hiding it would strand the reader without context for their choice.
  const showProtectedChoice =
    preview != null && (preview.protected_series_count > 0 || includeProtected)
  const canConfirm =
    !commitMutation.isPending &&
    !previewQuery.isPending &&
    !previewQuery.isFetching &&
    !previewQuery.isError &&
    preview != null &&
    !preview.nothing_to_stop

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
          {success.operationId != null && (
            <button
              type="button"
              onClick={() => restoreMutation.mutate(success.operationId as number)}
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
          {previewQuery.isPending && <p className="text-sm text-[var(--theme-text-muted)]">Checking what will stop…</p>}
          {previewQuery.isError && (
            <p role="alert" className="text-sm text-[var(--theme-error)]">
              Could not check what will stop.{' '}
              <button type="button" className="font-bold underline" onClick={() => void previewQuery.refetch()}>
                Try again
              </button>
            </p>
          )}
          {preview && preview.nothing_to_stop && (
            <p className="text-sm text-[var(--theme-text-muted)]">
              Already stopped — no unread issues remain to stop for {subjectLabel}. Your read
              history and ratings are untouched.
            </p>
          )}
          {preview && !preview.nothing_to_stop && (
            <>
              <p className="text-sm font-bold text-[var(--theme-text-primary)]">
                {isSeries
                  ? `Stop reading ${props.title}?`
                  : props.intent === 'whole_list'
                    ? `Abandon the remaining ${props.listName}?`
                    : `Abandon everything from ${props.anchorLabel} onward in ${props.listName}?`}
              </p>
              <p className="text-sm text-[var(--theme-text-muted)]">
                {preview.series_count} {plural(preview.series_count, 'series', 'series')} ·{' '}
                {preview.unread_issue_count} unread{' '}
                {plural(preview.unread_issue_count, 'issue', 'issues')} will stop
                {isSeries ? ` for ${props.title}` : ''}. Other series and their order stay as
                they are.
              </p>
              {otherListNames.length > 0 && !showProtectedChoice && (
                <p className="text-sm text-[var(--theme-text-muted)]">
                  Also in {otherListNames.join(', ')} — those lists stay; this series will be
                  skipped there too.
                </p>
              )}
              {showProtectedChoice && (
                <fieldset className="space-y-2 rounded-xl border border-[var(--theme-border)] p-3">
                  <legend className="px-1 text-sm font-bold text-[var(--theme-text-primary)]">
                    Shared series
                  </legend>
                  <p className="text-sm text-[var(--theme-text-muted)]">
                    {preview.protected_series_count > 0 ? (
                      <>
                        {preview.protected_series_count}{' '}
                        {plural(preview.protected_series_count, 'series is', 'series are')} also in
                        another active list
                        {otherListNames.length > 0 ? ` (${otherListNames.join(', ')})` : ''}. Those
                        lists stay either way.
                      </>
                    ) : (
                      <>Shared series will stop everywhere too. The other lists themselves stay intact.</>
                    )}
                  </p>
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-muted)]">
                    <input
                      type="radio"
                      name={`${choiceId}-protected`}
                      checked={!includeProtected}
                      onChange={() => setIncludeProtected(false)}
                      disabled={commitMutation.isPending}
                      className="mt-1"
                    />
                    <span>Stop only here — shared series keep their other lists (recommended)</span>
                  </label>
                  <label className="flex items-start gap-2 text-sm text-[var(--theme-text-muted)]">
                    <input
                      type="radio"
                      name={`${choiceId}-protected`}
                      checked={includeProtected}
                      onChange={() => setIncludeProtected(true)}
                      disabled={commitMutation.isPending}
                      className="mt-1"
                    />
                    <span>Stop shared series everywhere too</span>
                  </label>
                  {committing && <p className="text-xs text-[var(--theme-text-dim)]">Updating the summary…</p>}
                </fieldset>
              )}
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
            {!preview?.nothing_to_stop && (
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
