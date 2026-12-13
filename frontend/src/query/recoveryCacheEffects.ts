import type { QueryClient } from '@tanstack/react-query'
import { invalidateAfterIssueEdit, invalidateAfterReaderProgress, invalidateAfterUndo } from './cacheEffects'
import { notifyReaderProgressChanged } from './crossTabDataSync'
import { queryKeys } from './queryKeys'

/**
 * Recovery cache effects (#6159).
 *
 * A recovery mutation restores read state, queue membership, provider
 * mappings or list membership, so the issuing surface and Roll eligibility
 * must reconcile together. These helpers compose the canonical
 * `cacheEffects` passes and announce the committed progress to other tabs;
 * they are kept out of the baselined `cacheEffects` module so that module
 * stays inside its file-size cap.
 */

/**
 * Reconcile a committed mapping recovery (confirm, replace, remove or sibling
 * mapping) and announce it to other tabs.
 *
 * The shared reader-progress pass refreshes the Roll pool/bootstrap, Queue
 * rows, Reading List/Plan readers, History/activity and reader stats, the
 * shared issue-card batches and the Thread projections in one bounded
 * invalidation. It is deliberately used instead of a mapping-only subset:
 * confirming an identity also changes read-order blockers and history rows.
 * The ambient creator showcase is refreshed in the same pass because a
 * mapping change rewrites its sampled creator attribution and covers (#6267).
 */
export async function invalidateAfterMappingRecovery(client: QueryClient): Promise<void> {
  notifyReaderProgressChanged()
  await Promise.all([
    invalidateAfterReaderProgress(client),
    // A confirmed, replaced or removed identity changes the showcase's creator
    // attribution and stored cover, so the ambient gallery must not keep the
    // previous mapping for the rest of the session (#6267).
    client.invalidateQueries({ queryKey: queryKeys.creators.showcase(), exact: true }),
  ])
}

/**
 * Reconcile a committed read-state reversal (bulk undo or restore) and
 * announce it to other tabs.
 *
 * `invalidateAfterUndo` already refreshes the queue, Roll bootstrap, session
 * snapshots, undo lists, History and the plan/list readers. A reversal can
 * additionally reactivate a finished series and change neighboring issues'
 * reader context, so those two projections join the same pass. Queue pages are
 * reset by the composed helper, so a reload starts from a fresh first page
 * instead of replaying pre-undo cursors.
 */
export async function invalidateAfterRecoveryUndo(client: QueryClient): Promise<void> {
  notifyReaderProgressChanged()
  await Promise.all([
    invalidateAfterUndo(client),
    client.invalidateQueries({ queryKey: queryKeys.completed.pages() }),
    client.invalidateQueries({ queryKey: queryKeys.readerContext.all }),
  ])
}

/**
 * Reconcile a committed bulk read and announce it to other tabs.
 *
 * The read itself is an issue edit, so the canonical edit pass owns the local
 * refresh. Announcing it here lets another tab reconcile its already-open
 * Roll, Queue, Reading List and History surfaces without a reload.
 */
export async function invalidateAfterBulkReadCommit(
  client: QueryClient,
  threadId: number,
): Promise<void> {
  notifyReaderProgressChanged()
  await invalidateAfterIssueEdit(client, threadId)
}

/**
 * Reconcile every surface a duplicate reconciliation apply or undo rewrites.
 *
 * Merging two owned issues moves read events, ratings, list entries and
 * provider mappings, so this is a read-state reversal, not only a detection
 * refresh: the shared reversal pass reconciles Queue, Roll, History, Reading
 * List and plan readers, while the detection list and reading graph re-read
 * the canonical/alias state that just changed.
 */
export async function invalidateAfterDuplicateReconciliation(
  client: QueryClient,
): Promise<void> {
  await Promise.all([
    invalidateAfterRecoveryUndo(client),
    client.invalidateQueries({
      queryKey: queryKeys.issueDuplicateReconciliation.all,
    }),
    client.invalidateQueries({ queryKey: queryKeys.readingGraph.all }),
  ])
}

/**
 * Reconcile this tab after another tab committed reader progress.
 *
 * One prefix-level pass refreshes Roll, Queue, the Reading List/Plan readers
 * and History. No per-row key is requested and no fetch hook is added: each
 * mounted surface keeps its own single bounded request.
 */
export async function invalidateAfterReaderProgressCrossTabChange(
  client: QueryClient,
): Promise<void> {
  await invalidateAfterReaderProgress(client)
}
