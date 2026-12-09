import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { dependenciesApi } from '../../services/api-dependencies'
import { useIssueCards } from '../../hooks/useIssueCards'
import { queryKeys } from '../../query/queryKeys'
import type { RollPendingSelection } from '../../state/rollPendingSelection'
import type {
  RollRecoveryBlocker,
  RollRecoveryDiagnostic,
  RollRecoveryInfo,
  RollRecoveryPrerequisite,
} from '../../types/rollPool'

interface UseRollRecoveryResult {
  recovery: RollRecoveryInfo | null
  isLoading: boolean
  error: Error | null
}

function prerequisiteLabel(sourceThreadTitle: string, sourceIssueNumber: string): string {
  return sourceIssueNumber ? `${sourceThreadTitle} #${sourceIssueNumber}` : sourceThreadTitle
}

/** Normalize any query failure into the concrete Error the card renders. */
function toError(value: unknown): Error {
  // SAFETY: TanStack Query types `error` as `Error` once a query has failed;
  // the default keeps a thrown non-Error from widening the render contract.
  return value instanceof Error ? value : new Error('Recovery diagnostics failed to load')
}

/**
 * Build the blocked-roll recovery context from the canonical dependency
 * diagnostics resource (#6496): `GET /v2/issues/{issue_id}/dependencies`
 * names the exact prerequisites of the browser-owned pending issue, one
 * bounded card batch proves which are still unread, and one batched
 * eligibility read marks which of their series are readable now. No
 * aggregate Roll read is involved, and an unblocked pending issue (no
 * unread incoming prerequisites) renders no recovery card.
 */
export function useRollRecovery(
  threadId: number | null | undefined,
  selection: RollPendingSelection | null,
): UseRollRecoveryResult {
  const pendingIssueId = selection != null && selection.threadId === threadId
    ? selection.issueId
    : null
  const enabled = pendingIssueId != null

  const dependenciesQuery = useQuery({
    queryKey: pendingIssueId != null ? queryKeys.dependencies.issueDependencies(pendingIssueId) : [],
    queryFn: () => dependenciesApi.getIssueDependencies(pendingIssueId!),
    enabled,
    retry: false,
  })

  const incoming = useMemo(
    () => dependenciesQuery.data?.incoming ?? [],
    [dependenciesQuery.data],
  )
  const sourceIssueIds = useMemo(
    () => incoming.map((edge) => edge.source_issue_id),
    [incoming],
  )
  const cardsQuery = useIssueCards(sourceIssueIds, { enabled: enabled && sourceIssueIds.length > 0 })
  const cardByIssueId = useMemo(
    () => new Map((cardsQuery.data ?? []).map((card) => [card.issue_id, card])),
    [cardsQuery.data],
  )

  const unreadIncoming = useMemo(
    () => incoming.filter((edge) => {
      const card = cardByIssueId.get(edge.source_issue_id)
      return card == null || card.status !== 'read'
    }),
    [cardByIssueId, incoming],
  )
  const unreadThreadIds = useMemo(
    () => [...new Set(unreadIncoming.map((edge) => edge.source_thread_id))].sort((a, b) => a - b),
    [unreadIncoming],
  )

  const eligibilityQuery = useQuery({
    queryKey: queryKeys.dependencies.blockingBatch(unreadThreadIds),
    queryFn: () => dependenciesApi.getBatchBlockingInfo(unreadThreadIds),
    enabled: enabled && unreadThreadIds.length > 0,
    retry: false,
  })

  const blockedThreadIds = useMemo(() => {
    const blocked = new Set<number>()
    const threads = eligibilityQuery.data?.threads ?? {}
    for (const [threadIdKey, info] of Object.entries(threads)) {
      if (info?.is_blocked) blocked.add(Number(threadIdKey))
    }
    return blocked
  }, [eligibilityQuery.data])

  const recovery = useMemo<RollRecoveryInfo | null>(() => {
    if (!enabled || threadId == null || unreadIncoming.length === 0) return null

    const directBlockers: RollRecoveryBlocker[] = unreadIncoming.map((edge) => ({
      rule_id: null,
      source_type: 'issue',
      source_id: edge.source_issue_id,
      source_label: prerequisiteLabel(edge.source_thread_title, edge.source_issue_number),
      satisfaction_type: 'item_read',
      satisfied: false,
      causing_issue_ids: [edge.source_issue_id],
      causing_member_issue_ids: [],
      note: null,
    }))
    const readablePrerequisites: RollRecoveryPrerequisite[] = unreadIncoming.map((edge) => ({
      node_type: 'issue',
      node_id: edge.source_issue_id,
      label: prerequisiteLabel(edge.source_thread_title, edge.source_issue_number),
      is_readable: !blockedThreadIds.has(edge.source_thread_id),
    }))
    const diagnostics: RollRecoveryDiagnostic[] = pendingIssueId != null
      && unreadIncoming.some((edge) => edge.source_issue_id === pendingIssueId)
      ? [{ code: 'cycle_detected', node_type: 'issue', node_id: pendingIssueId }]
      : []

    return {
      original_thread_id: threadId,
      original_thread_title: selection?.title ?? '',
      direct_blockers: directBlockers,
      readable_prerequisites: readablePrerequisites,
      chains: readablePrerequisites.map((prerequisite) => [{
        node_type: prerequisite.node_type,
        node_id: prerequisite.node_id,
        label: prerequisite.label,
        is_readable: prerequisite.is_readable !== false,
      }]),
      diagnostics,
    }
  }, [blockedThreadIds, enabled, pendingIssueId, selection, threadId, unreadIncoming])

  const isLoading = enabled && (
    dependenciesQuery.isPending
    || (sourceIssueIds.length > 0 && cardsQuery.isPending)
  )
  const error = dependenciesQuery.isError
    ? toError(dependenciesQuery.error)
    : null

  return { recovery, isLoading, error }
}
