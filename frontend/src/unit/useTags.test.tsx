import { act, renderHook, waitFor } from '@testing-library/react'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import {
  useAssignTag,
  useBulkAssignTag,
  useBulkUnassignTag,
  useCreateTag,
  useDeleteTag,
  useEffectiveTags,
  useTag,
  useTags,
  useTagUsage,
  useThreadIssuesEffectiveTags,
  useUnassignTag,
  useUpdateTag,
} from '../hooks/useTags'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import type {
  AssignTagPayload,
  BulkAssignPayload,
  CreateTagPayload,
  UpdateTagPayload,
} from '../services/api-tags'
import {
  installNetworkLedger,
  type HandlerMap,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const TAGS = '/api/v2/tags'
const originalAdapter = api.defaults.adapter

/** Ledger handlers keyed by `METHOD path`; each test serves what it needs. */
let served: HandlerMap
let ledger: NetworkLedger
/** A write body one of the tag hooks sends. */
type TagWriteBody = CreateTagPayload | UpdateTagPayload | AssignTagPayload | BulkAssignPayload
/** JSON bodies the hooks sent, keyed by `METHOD path`. */
let bodies: Record<string, TagWriteBody>

function serve(key: string, data: unknown) {
  served[key] = () => ({ data })
}

/** The tag endpoints the hooks reached, in order, without the CSRF bootstrap. */
function calls(): string[] {
  return ledger.requests()
    .filter((request) => request.path.startsWith(TAGS))
    .map((request) => `${request.method} ${request.path}`)
}

function tag(id: number, scope: 'global' | 'private' = 'private') {
  return {
    id,
    name: `Tag ${id}`,
    normalized_name: `tag ${id}`,
    scope,
    owner_user_id: 1,
    color: '#DC2626',
    created_at: '',
    updated_at: '',
  }
}

function assignment(tagId: number) {
  return {
    id: 1,
    tag_id: tagId,
    target_type: 'Issue' as const,
    target_id: 2,
    created_at: '',
  }
}

beforeEach(() => {
  vi.restoreAllMocks()
  served = {}
  bodies = {}
  ledger = installNetworkLedger(api, { handlers: served })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = (config) => {
    if (config.data !== undefined) {
      // SAFETY: every tag write sends one of the TagWriteBody payloads as JSON.
      // Axios stringifies objects by default before the adapter runs, but handle
      // both string and object cases defensively.
      const raw = config.data
      const parsed = typeof raw === 'string' ? JSON.parse(raw) : raw
      bodies[`${(config.method ?? 'get').toUpperCase()} /api${config.url ?? ''}`] = parsed as TagWriteBody
    }
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

describe('useTags', () => {
  it('queries the canonical list key and sends the trimmed filter', async () => {
    serve(`GET ${TAGS}`, { tags: [tag(1)] })

    const { result } = renderHook(() => useTags(' physical '))
    await waitFor(() => expect(result.current.data?.tags).toHaveLength(1))

    const [list] = ledger.requests().filter((request) => request.path === TAGS)
    expect(list.query).toEqual({ search: ['physical'] })
    expect(result.current.data).toEqual({ tags: [tag(1)] })
  })
})

describe('useTag', () => {
  it('stays disabled without an id', () => {
    const { result } = renderHook(() => useTag(null))

    expect(result.current.fetchStatus).toBe('idle')
    expect(calls()).toEqual([])
  })

  it('loads one tag by id', async () => {
    serve(`GET ${TAGS}/4`, tag(4))

    const { result } = renderHook(() => useTag(4))
    await waitFor(() => expect(result.current.data?.id).toBe(4))
    expect(calls()).toEqual([`GET ${TAGS}/4`])
  })
})

describe('useEffectiveTags', () => {
  it.each([
    ['Issue' as const, 'issues'],
    ['Thread' as const, 'threads'],
    ['ContinuityPlan' as const, 'plans'],
  ])('routes %s targets to the matching effective endpoint', async (targetType, segment) => {
    serve(`GET ${TAGS}/effective/${segment}/5`, {
      target_type: targetType,
      target_id: 5,
      direct_tags: [],
      effective_tags: [],
    })

    const { result } = renderHook(() => useEffectiveTags(targetType, 5))
    await waitFor(() => expect(result.current.data?.target_id).toBe(5))
    expect(calls()).toEqual([`GET ${TAGS}/effective/${segment}/5`])
  })

  it('stays disabled without both a target type and id', () => {
    const { result } = renderHook(() => useEffectiveTags(null, 5))
    expect(result.current.fetchStatus).toBe('idle')
    expect(calls()).toEqual([])
  })

  it('refetches after a retry request', async () => {
    served[`GET ${TAGS}/effective/issues/11`] = () => ({ status: 500, data: { detail: 'boom' } })
    const { result } = renderHook(() => useEffectiveTags('Issue', 11))

    await waitFor(() => expect(result.current.isError).toBe(true))

    serve(`GET ${TAGS}/effective/issues/11`, {
      target_type: 'Issue',
      target_id: 11,
      direct_tags: [],
      effective_tags: [],
    })
    await act(async () => {
      await result.current.refetch()
    })
    await waitFor(() => expect(result.current.isError).toBe(false))
    expect(result.current.data?.target_id).toBe(11)
  })
})

describe('useThreadIssuesEffectiveTags (issue #3422)', () => {
  it('loads bulk effective tags under the canonical thread-issues key', async () => {
    serve(`GET ${TAGS}/effective/threads/4/issues`, { thread_id: 4, issues: [] })

    const { result } = renderHook(() => useThreadIssuesEffectiveTags(4))
    await waitFor(() => expect(result.current.data?.thread_id).toBe(4))

    expect(calls()).toEqual([`GET ${TAGS}/effective/threads/4/issues`])
    expect(queryClient.getQueryData(queryKeys.tags.effectiveForThreadIssues(4))).toEqual({
      thread_id: 4,
      issues: [],
    })
  })

  it('stays disabled without a thread id or when gated off', () => {
    const { result: withoutId } = renderHook(() => useThreadIssuesEffectiveTags(null))
    expect(withoutId.current.fetchStatus).toBe('idle')

    const { result: gated } = renderHook(() => useThreadIssuesEffectiveTags(4, false))
    expect(gated.current.fetchStatus).toBe('idle')
    expect(calls()).toEqual([])
  })
})

describe('useTagUsage', () => {
  it('stays disabled without an id', () => {
    const { result } = renderHook(() => useTagUsage(null))
    expect(result.current.fetchStatus).toBe('idle')
    expect(calls()).toEqual([])
  })

  it('loads usage counts for the delete confirmation', async () => {
    serve(`GET ${TAGS}/2/usage`, {
      tag_id: 2,
      total_assignments: 3,
      assignments_by_target_type: { Issue: 3 },
      references_removed_by_consumers: {},
    })

    const { result } = renderHook(() => useTagUsage(2))
    await waitFor(() => expect(result.current.data?.total_assignments).toBe(3))
    expect(calls()).toEqual([`GET ${TAGS}/2/usage`])
  })
})

describe('tag mutations', () => {
  it('creates a tag and invalidates every tag cache', async () => {
    serve(`POST ${TAGS}`, {
      tag: tag(6),
      redirected_to_global: false,
      near_matches: [],
    })
    const invalidate = vi.spyOn(queryClient, 'invalidateQueries')

    const { result } = renderHook(() => useCreateTag())
    await act(async () => {
      await result.current.mutateAsync({ name: 'Tag 6' })
    })

    expect(bodies[`POST ${TAGS}`]).toEqual({ name: 'Tag 6' })
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.tags.all })
  })

  it('renames a tag', async () => {
    serve(`PATCH ${TAGS}/6`, tag(6))
    const { result } = renderHook(() => useUpdateTag())
    await act(async () => {
      await result.current.mutateAsync({ id: 6, data: { name: 'Renamed' } })
    })
    expect(bodies[`PATCH ${TAGS}/6`]).toEqual({ name: 'Renamed' })
  })

  it('deletes a tag', async () => {
    serve(`DELETE ${TAGS}/6`, {
      tag_id: 6,
      assignments_removed: 1,
      references_removed_by_consumers: {},
    })
    const { result } = renderHook(() => useDeleteTag())
    await act(async () => {
      await result.current.mutateAsync(6)
    })
    expect(calls()).toContain(`DELETE ${TAGS}/6`)
  })

  it('assigns and unassigns a single tag on a target', async () => {
    serve(`POST ${TAGS}/7/assignments`, assignment(7))
    serve(`DELETE ${TAGS}/7/assignments/Issue/2`, assignment(7))

    const { result: assign } = renderHook(() => useAssignTag())
    await act(async () => {
      await assign.current.mutateAsync({ id: 7, data: { target_type: 'Issue', target_id: 2 } })
    })
    expect(bodies[`POST ${TAGS}/7/assignments`]).toEqual({
      target_type: 'Issue',
      target_id: 2,
    })

    const { result: unassign } = renderHook(() => useUnassignTag())
    await act(async () => {
      await unassign.current.mutateAsync({ id: 7, data: { target_type: 'Issue', target_id: 2 } })
    })
    expect(calls()).toContain(`DELETE ${TAGS}/7/assignments/Issue/2`)
  })

  it('bulk assigns and bulk unassigns across many targets', async () => {
    const batch = {
      tag_id: 8,
      target_type: 'Issue',
      requested_ids: [1, 2],
      affected_ids: [1],
      already_ids: [2],
      still_inherited_ids: [],
    }
    serve(`POST ${TAGS}/8/assignment-batches`, batch)
    serve(`POST ${TAGS}/8/unassignment-batches`, batch)

    const { result: bulkAssign } = renderHook(() => useBulkAssignTag())
    await act(async () => {
      await bulkAssign.current.mutateAsync({
        id: 8,
        data: { target_type: 'Issue', target_ids: [1, 2] },
      })
    })
    expect(bodies[`POST ${TAGS}/8/assignment-batches`]).toEqual({
      target_type: 'Issue',
      target_ids: [1, 2],
    })

    const { result: bulkUnassign } = renderHook(() => useBulkUnassignTag())
    await act(async () => {
      await bulkUnassign.current.mutateAsync({
        id: 8,
        data: { target_type: 'Issue', target_ids: [1, 2] },
      })
    })
    expect(bodies[`POST ${TAGS}/8/unassignment-batches`]).toEqual({
      target_type: 'Issue',
      target_ids: [1, 2],
    })
  })

  it('surfaces mutation failures instead of resolving them silently', async () => {
    served[`POST ${TAGS}/9/assignments`] = () => ({ status: 403, data: { detail: 'only admins can do that' } })
    const { result } = renderHook(() => useAssignTag())

    await expect(
      act(async () =>
        result.current.mutateAsync({ id: 9, data: { target_type: 'Issue', target_id: 3 } }),
      ),
    ).rejects.toMatchObject({ response: { status: 403, data: { detail: 'only admins can do that' } } })
    expect(calls()).toEqual([`POST ${TAGS}/9/assignments`])
  })
})
