import { useMemo } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useBlockedThreadIds } from '../../hooks/useDependencies'
import { indexIssueCards, useIssueCards } from '../../hooks/useIssueCards'
import { queryKeys } from '../../query/queryKeys'
import { dependenciesApi } from '../../services/api-dependencies'
import type { IssueDependenciesResponse } from '../../types'
import type { RollPendingSelection } from '../../state/rollPendingSelection'
import type {
  RollRecoveryBlocker,
  RollRecoveryChainNode,
  RollRecoveryDiagnostic,
  RollRecoveryInfo,
  RollRecoveryPrerequisite,
} from '../../types/rollBootstrap'

/**
 * Bounds for the browser-side recovery walk.
 *
 * The depth matches the server's own recovery traversal (32). The node and
 * chain bounds are deliberately tighter: this walk runs as a sequence of
 * canonical per-issue dependency reads, so it must stay small enough that a
 * malformed graph can never turn one recovery card into an unbounded request
 * fan-out. Hitting a bound is reported through the same diagnostics the card
 * already presents; it never silently looks like a complete chain.
 */
export const RECOVERY_MAX_DEPTH = 32
export const RECOVERY_MAX_NODES = 64
export const RECOVERY_MAX_CHAINS = 100

export interface RollRecoveryLimits {
  maxDepth: number
  maxNodes: number
  maxChains: number
}

const DEFAULT_LIMITS: RollRecoveryLimits = {
  maxDepth: RECOVERY_MAX_DEPTH,
  maxNodes: RECOVERY_MAX_NODES,
  maxChains: RECOVERY_MAX_CHAINS,
}

/** One incoming prerequisite edge discovered while walking upstream. */
export interface RollRecoveryGraphEdge {
  sourceIssueId: number
  sourceIssueNumber: string
  sourceThreadId: number
  sourceThreadTitle: string
  /** The blocked issue this edge points at. */
  targetIssueId: number
}

/** Bounded upstream graph plus the chains and diagnostics the card presents. */
export interface RollRecoveryGraph {
  edges: RollRecoveryGraphEdge[]
  /** Ordered issue ids from a direct prerequisite to an upstream leaf (or bound). */
  chains: number[][]
  diagnostics: RollRecoveryDiagnostic[]
}

function diagnosticKey(diagnostic: RollRecoveryDiagnostic): string {
  return `${diagnostic.code}:${diagnostic.node_type}:${diagnostic.node_id}:${diagnostic.limit ?? ''}`
}

/**
 * Walk the canonical issue dependency edges upstream from the pending issue.
 *
 * This reuses `GET /api/v2/issues/{issue_id}/dependencies` as the only graph
 * authority: it never re-derives eligibility, never follows outgoing edges and
 * never calls an aggregate. The walk is breadth-first, expands each issue at
 * most once and stops at the same depth the server uses (32) or at a tighter
 * node/chain bound. Cycles, depth exhaustion and node exhaustion become the
 * existing bounded-traversal diagnostics instead of being presented as a
 * complete path.
 *
 * @param pendingIssueId - The exact browser-owned issue whose roll is blocked.
 * @param getIssueDependencies - Canonical per-issue dependency read.
 * @param limits - Overridable bounds for focused tests.
 * @returns Discovered incoming edges, upstream chains and traversal diagnostics.
 */
export async function loadRollRecoveryGraph(
  pendingIssueId: number,
  getIssueDependencies: (issueId: number) => Promise<IssueDependenciesResponse>,
  limits: RollRecoveryLimits = DEFAULT_LIMITS,
): Promise<RollRecoveryGraph> {
  const edges = new Map<string, RollRecoveryGraphEdge>()
  const chains: number[][] = []
  const chainKeys = new Set<string>()
  const diagnostics: RollRecoveryDiagnostic[] = []
  const diagnosticKeys = new Set<string>()
  const expanded = new Set<number>()
  const queued = new Set<number>([pendingIssueId])
  const queue: Array<{ issueId: number; path: number[] }> = [
    { issueId: pendingIssueId, path: [pendingIssueId] },
  ]
  let nodeLimitHit = false

  const addDiagnostic = (diagnostic: RollRecoveryDiagnostic): void => {
    const key = diagnosticKey(diagnostic)
    if (diagnosticKeys.has(key)) return
    diagnosticKeys.add(key)
    diagnostics.push(diagnostic)
  }

  const addChain = (chain: number[]): void => {
    if (chain.length === 0) return
    const key = chain.join('>')
    if (chainKeys.has(key)) return
    if (chains.length >= limits.maxChains) {
      addDiagnostic({
        code: 'node_limit_exceeded',
        node_type: 'issue',
        node_id: chain[chain.length - 1],
        limit: limits.maxChains,
      })
      return
    }
    chainKeys.add(key)
    chains.push(chain)
  }

  while (queue.length > 0) {
    if (expanded.size >= limits.maxNodes) {
      nodeLimitHit = true
      break
    }
    const current = queue.shift()!
    if (expanded.has(current.issueId)) {
      // Reached again through another path: record the shared prefix and let
      // the single expansion own the deeper continuation.
      addChain(current.path.slice(1))
      continue
    }
    expanded.add(current.issueId)
    const response = await getIssueDependencies(current.issueId)

    if (response.incoming.length === 0) {
      addChain(current.path.slice(1))
      continue
    }

    for (const edge of response.incoming) {
      const sourceIssueId = edge.source_issue_id
      const edgeKey = `${sourceIssueId}>${current.issueId}`
      if (!edges.has(edgeKey)) {
        edges.set(edgeKey, {
          sourceIssueId,
          sourceIssueNumber: edge.source_issue_number,
          sourceThreadId: edge.source_thread_id,
          sourceThreadTitle: edge.source_thread_title,
          targetIssueId: current.issueId,
        })
      }

      const nextPath = [...current.path, sourceIssueId]
      if (current.path.includes(sourceIssueId)) {
        addDiagnostic({ code: 'cycle_detected', node_type: 'issue', node_id: sourceIssueId })
        addChain(nextPath.slice(1))
        continue
      }
      if (current.path.length - 1 >= limits.maxDepth) {
        addDiagnostic({
          code: 'depth_limit_exceeded',
          node_type: 'issue',
          node_id: sourceIssueId,
          limit: limits.maxDepth,
        })
        addChain(current.path.slice(1))
        continue
      }
      if (expanded.has(sourceIssueId) || queued.has(sourceIssueId)) {
        // The node is already being walked through another path; keep this
        // path as a bounded prefix instead of queuing the same expansion again.
        addChain(nextPath.slice(1))
        continue
      }
      queued.add(sourceIssueId)
      queue.push({ issueId: sourceIssueId, path: nextPath })
    }
  }

  if (nodeLimitHit || queue.length > 0) {
    addDiagnostic({
      code: 'node_limit_exceeded',
      node_type: 'issue',
      node_id: queue[0]?.issueId ?? pendingIssueId,
      limit: limits.maxNodes,
    })
  }

  return { edges: [...edges.values()], chains, diagnostics }
}

function issueLabel(edge: RollRecoveryGraphEdge): string {
  return edge.sourceIssueNumber
    ? `${edge.sourceThreadTitle} #${edge.sourceIssueNumber}`
    : edge.sourceThreadTitle
}

export interface UseRollRecoveryResult {
  recovery: RollRecoveryInfo | null
  isLoading: boolean
  error: Error | null
}

/**
 * Build the blocked-roll recovery context from canonical dependency
 * diagnostics (#6496).
 *
 * `GET /api/v2/issues/{issue_id}/dependencies` names the exact prerequisites
 * of the browser-owned pending issue, one bounded card batch proves which are
 * still unread, and `GET /api/v2/dependencies/blocked` marks which of their
 * series are readable now. No Roll Bootstrap read is involved, and an
 * unblocked pending issue (no unread incoming prerequisite) renders no card.
 *
 * @param threadId - The pending series currently shown by the Roll page.
 * @param selection - The browser-owned pending selection, if any.
 * @returns Recovery presentation data plus its loading and failure state.
 */
export function useRollRecovery(
  threadId: number | null | undefined,
  selection: RollPendingSelection | null,
): UseRollRecoveryResult {
  const pendingIssueId = selection != null && threadId != null && selection.threadId === threadId
    ? selection.issueId
    : null
  const enabled = pendingIssueId != null

  const graphQuery = useQuery({
    queryKey: pendingIssueId != null ? queryKeys.dependencies.recoveryGraph(pendingIssueId) : [],
    queryFn: () => loadRollRecoveryGraph(
      pendingIssueId!,
      (issueId) => dependenciesApi.getIssueDependencies(issueId),
    ),
    enabled,
    retry: false,
  })

  const edges = useMemo(() => graphQuery.data?.edges ?? [], [graphQuery.data])
  const sourceIssueIds = useMemo(
    () => [...new Set(edges.map((edge) => edge.sourceIssueId))],
    [edges],
  )
  const cardsQuery = useIssueCards(sourceIssueIds, {
    enabled: enabled && sourceIssueIds.length > 0,
  })
  const cardsByIssue = useMemo(() => indexIssueCards(cardsQuery.data), [cardsQuery.data])

  const unreadEdges = useMemo(
    () => edges.filter((edge) => {
      const card = cardsByIssue.get(edge.sourceIssueId)
      // A card that has not loaded yet cannot prove the prerequisite read, so
      // it stays visible rather than hiding a real blocker.
      return card == null || card.status !== 'read'
    }),
    [cardsByIssue, edges],
  )
  const sourceThreadIds = useMemo(
    () => [...new Set(unreadEdges.map((edge) => edge.sourceThreadId))].sort((a, b) => a - b),
    [unreadEdges],
  )
  const blockedQuery = useBlockedThreadIds(enabled && sourceThreadIds.length > 0)
  const blockedThreadIds = useMemo(
    () => new Set(blockedQuery.data ?? []),
    [blockedQuery.data],
  )

  const recovery = useMemo<RollRecoveryInfo | null>(() => {
    if (!enabled || threadId == null) return null
    const directEdges = unreadEdges.filter((edge) => edge.targetIssueId === pendingIssueId)
    if (directEdges.length === 0) return null

    const threadIdByIssue = new Map<number, number>()
    const labelByIssue = new Map<number, string>()
    for (const edge of edges) {
      threadIdByIssue.set(edge.sourceIssueId, edge.sourceThreadId)
      labelByIssue.set(edge.sourceIssueId, issueLabel(edge))
    }
    const isReadable = (issueId: number): boolean => {
      const sourceThreadId = threadIdByIssue.get(issueId)
      return sourceThreadId == null || !blockedThreadIds.has(sourceThreadId)
    }

    const directBlockers: RollRecoveryBlocker[] = directEdges.map((edge) => ({
      rule_id: null,
      source_type: 'issue',
      source_id: edge.sourceIssueId,
      source_label: issueLabel(edge),
      satisfaction_type: 'item_read',
      satisfied: false,
      causing_issue_ids: [edge.sourceIssueId],
      causing_member_issue_ids: [],
      note: null,
    }))

    const recommendations: RollRecoveryPrerequisite[] = []
    const recommended = new Set<number>()
    for (const edge of directEdges) {
      if (recommended.has(edge.sourceIssueId)) continue
      recommended.add(edge.sourceIssueId)
      recommendations.push({
        node_type: 'issue',
        node_id: edge.sourceIssueId,
        label: issueLabel(edge),
        is_readable: isReadable(edge.sourceIssueId),
      })
    }
    for (const edge of unreadEdges) {
      if (recommended.has(edge.sourceIssueId) || !isReadable(edge.sourceIssueId)) continue
      recommended.add(edge.sourceIssueId)
      recommendations.push({
        node_type: 'issue',
        node_id: edge.sourceIssueId,
        label: issueLabel(edge),
        is_readable: true,
      })
    }

    const chains: RollRecoveryChainNode[][] = (graphQuery.data?.chains ?? []).map((chain) =>
      chain.map((issueId) => ({
        node_type: 'issue' as const,
        node_id: issueId,
        label: labelByIssue.get(issueId) ?? 'Required issue',
        is_readable: isReadable(issueId),
      })),
    )

    return {
      original_thread_id: threadId,
      original_thread_title: selection?.title ?? '',
      direct_blockers: directBlockers,
      readable_prerequisites: recommendations,
      chains,
      diagnostics: graphQuery.data?.diagnostics ?? [],
    }
  }, [
    blockedThreadIds,
    edges,
    enabled,
    graphQuery.data,
    pendingIssueId,
    selection,
    threadId,
    unreadEdges,
  ])

  const isLoading = enabled && (
    graphQuery.isPending
    || (sourceIssueIds.length > 0 && cardsQuery.isPending)
    || (sourceThreadIds.length > 0 && blockedQuery.isPending)
  )
  const error = graphQuery.error instanceof Error
    ? graphQuery.error
    : blockedQuery.error instanceof Error
      ? blockedQuery.error
      : null

  return { recovery, isLoading, error }
}
