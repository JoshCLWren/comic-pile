import { describe, expect, it, vi } from 'vitest'
import { loadRollRecoveryGraph } from '../pages/RollPage/useRollRecovery'
import type { IssueDependenciesResponse } from '../types'

function edge(sourceIssueId: number, sourceThreadId = sourceIssueId) {
  return {
    dependency_id: sourceIssueId,
    source_issue_id: sourceIssueId,
    source_issue_number: String(sourceIssueId),
    source_thread_id: sourceThreadId,
    source_thread_title: `Series ${sourceIssueId}`,
  }
}

function graph(incoming: Record<number, number[]>): (issueId: number) => Promise<IssueDependenciesResponse> {
  return vi.fn(async (issueId: number) => ({
    issue_id: issueId,
    incoming: (incoming[issueId] ?? []).map((source) => edge(source)),
    outgoing: [],
  }))
}

const LIMITS = { maxDepth: 32, maxNodes: 64, maxChains: 100 }

describe('loadRollRecoveryGraph', () => {
  it('walks incoming edges into one ordered upstream chain', async () => {
    const result = await loadRollRecoveryGraph(
      1,
      graph({ 1: [2], 2: [3], 3: [4] }),
      LIMITS,
    )

    expect(result.edges.map((entry) => [entry.sourceIssueId, entry.targetIssueId])).toEqual([
      [2, 1],
      [3, 2],
      [4, 3],
    ])
    expect(result.chains).toEqual([[2, 3, 4]])
    expect(result.diagnostics).toEqual([])
  })

  it('ignores outgoing edges so a recovery walk never follows unrelated work', async () => {
    const getIssueDependencies = vi.fn(async (issueId: number) => ({
      issue_id: issueId,
      incoming: issueId === 1 ? [edge(2)] : [],
      outgoing: issueId === 1 ? [edge(99)] : [],
    }))

    const result = await loadRollRecoveryGraph(1, getIssueDependencies, LIMITS)

    expect(result.edges.map((entry) => entry.sourceIssueId)).toEqual([2])
    expect(getIssueDependencies).not.toHaveBeenCalledWith(99)
  })

  it('reports a cycle instead of expanding it forever', async () => {
    const result = await loadRollRecoveryGraph(
      1,
      graph({ 1: [2], 2: [3], 3: [2] }),
      LIMITS,
    )

    expect(result.diagnostics).toContainEqual({
      code: 'cycle_detected',
      node_type: 'issue',
      node_id: 2,
    })
    expect(result.chains).toContainEqual([2, 3, 2])
  })

  it('reports the depth bound with the same code the card presents', async () => {
    const result = await loadRollRecoveryGraph(
      1,
      graph({ 1: [2], 2: [3], 3: [4], 4: [5] }),
      { ...LIMITS, maxDepth: 2 },
    )

    expect(result.diagnostics).toContainEqual({
      code: 'depth_limit_exceeded',
      node_type: 'issue',
      node_id: 4,
      limit: 2,
    })
  })

  it('stops at the node bound and reports it', async () => {
    const result = await loadRollRecoveryGraph(
      1,
      graph({ 1: [2], 2: [3], 3: [4] }),
      { ...LIMITS, maxNodes: 2 },
    )

    expect(result.diagnostics).toContainEqual({
      code: 'node_limit_exceeded',
      node_type: 'issue',
      node_id: 3,
      limit: 2,
    })
  })

  it('bounds the number of presented chains', async () => {
    const result = await loadRollRecoveryGraph(
      1,
      graph({ 1: [2, 3], 2: [4, 5], 3: [6] }),
      { ...LIMITS, maxChains: 1 },
    )

    expect(result.chains).toHaveLength(1)
    expect(result.diagnostics).toContainEqual({
      code: 'node_limit_exceeded',
      node_type: 'issue',
      node_id: 5,
      limit: 1,
    })
  })
})
