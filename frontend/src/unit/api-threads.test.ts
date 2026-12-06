import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import { createThreadsApi } from '../services/api-threads'
import { createDependenciesApi, createIssueDependenciesApi } from '../services/api-dependencies'
import { createHttpClientStub } from './httpClientStub'

describe('threadsApi.get', () => {
  it('reads thread detail from the canonical v2 thread resource (#5970)', async () => {
    const client = createHttpClientStub()
    client.get.mockResolvedValueOnce({ id: 9, title: 'Saga' })

    const api = createThreadsApi(client)
    const result = await api.get(9)

    expect(client.get).toHaveBeenCalledTimes(1)
    expect(client.get).toHaveBeenCalledWith('/v2/threads/9')
    expect(result).toEqual({ id: 9, title: 'Saga' })
  })
})

describe('threadsApi.create', () => {
  it('posts to the canonical v2 threads collection (#5702)', async () => {
    const client = createHttpClientStub()
    const payload = { title: 'Saga', issues_remaining: 4 }
    client.post.mockResolvedValueOnce({ ...payload, id: 7 })

    const api = createThreadsApi(client)
    await api.create(payload)

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/threads', payload)
  })
})

describe('threadsApi.update', () => {
  it('patches the canonical v2 thread resource and derives update_mask (#5703)', async () => {
    const client = createHttpClientStub()
    client.patch.mockResolvedValueOnce({ id: 5, title: 'Renamed' })

    const api = createThreadsApi(client)
    await api.update(5, {
      title: 'Renamed',
      notes: 'kept',
      expected: { title: 'Old', notes: null, manual_creator_credits: [] },
    })

    expect(client.patch).toHaveBeenCalledTimes(1)
    expect(client.patch).toHaveBeenCalledWith('/v2/threads/5', {
      title: 'Renamed',
      notes: 'kept',
      update_mask: ['title', 'notes'],
      expected: { title: 'Old', notes: null, manual_creator_credits: [] },
    })
  })

  it('omits update_mask when the caller supplies no fields', async () => {
    const client = createHttpClientStub()
    client.patch.mockResolvedValueOnce({ id: 5 })

    const api = createThreadsApi(client)
    await api.update(5, {})

    expect(client.patch).toHaveBeenCalledTimes(1)
    expect(client.patch).toHaveBeenCalledWith('/v2/threads/5', {})
  })
})

describe('threadsApi.delete', () => {
  it('deletes the canonical v2 thread resource (#5703)', async () => {
    const client = createHttpClientStub()
    client.delete.mockResolvedValueOnce(undefined)

    const api = createThreadsApi(client)
    await api.delete(9)

    expect(client.delete).toHaveBeenCalledTimes(1)
    expect(client.delete).toHaveBeenCalledWith('/v2/threads/9')
  })
})

describe('threadsApi.checkExcludedStatus', () => {
  it('aggregates excluded and active ids across chunks', async () => {
    const client = createHttpClientStub()
    const ids = Array.from({ length: 1005 }, (_, index) => index + 1)
    client.post
      .mockResolvedValueOnce({
        excluded_thread_ids: [1, 2],
        active_thread_ids: [3, 4],
      })
      .mockResolvedValueOnce({
        excluded_thread_ids: [1005],
        active_thread_ids: [1004],
      })

    const api = createThreadsApi(client)
    const result = await api.checkExcludedStatus(ids)

    expect(client.post).toHaveBeenCalledTimes(2)
    expect(client.post).toHaveBeenNthCalledWith(1, '/v2/queue-exclusions/status:check', {
      thread_ids: ids.slice(0, 1000),
    })
    expect(client.post).toHaveBeenNthCalledWith(2, '/v2/queue-exclusions/status:check', {
      thread_ids: ids.slice(1000),
    })
    expect(result.excluded_thread_ids.sort((a, b) => a - b)).toEqual([1, 2, 1005])
    expect(result.active_thread_ids.sort((a, b) => a - b)).toEqual([3, 4, 1004])
  })

  it('treats missing active_thread_ids as empty', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ excluded_thread_ids: [7] })

    const api = createThreadsApi(client)
    const result = await api.checkExcludedStatus([7, 8])

    expect(result).toEqual({ excluded_thread_ids: [7], active_thread_ids: [] })
  })

  it('treats missing excluded_thread_ids as empty', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ active_thread_ids: [7] })

    const api = createThreadsApi(client)
    const result = await api.checkExcludedStatus([7, 8])

    expect(result).toEqual({ excluded_thread_ids: [], active_thread_ids: [7] })
  })
})

describe('retired v1 Thread custom actions (#5707)', () => {
  it('ships no server-authoritative current-issue or one-shot migration call', () => {
    const threadsSource = readFileSync(resolve(__dirname, '../services/api-threads.ts'), 'utf-8')
    const migrationSource = readFileSync(resolve(__dirname, '../services/api-migration.ts'), 'utf-8')

    expect(threadsSource).not.toContain(':setCurrentIssue')
    expect(migrationSource).not.toContain(':migrateToIssues')
  })
})

describe('threadsApi.checkPotentialDuplicates', () => {
  it('posts the advisory lookup to the v2 collection custom method (#5705)', async () => {
    const client = createHttpClientStub()
    const request = {
      title: 'Amazing Spider-Man',
      comicvine_volume_id: 4050,
      exclude_thread_id: 12,
    }
    client.post.mockResolvedValueOnce({ matches: [] })

    const api = createThreadsApi(client)
    const result = await api.checkPotentialDuplicates(request)

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/threads:checkDuplicates', request)
    expect(result).toEqual({ matches: [] })
  })

  it('sends only the fields the caller supplied', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ matches: [] })

    const api = createThreadsApi(client)
    await api.checkPotentialDuplicates({ title: 'Saga' })

    expect(client.post).toHaveBeenCalledWith('/v2/threads:checkDuplicates', {
      title: 'Saga',
    })
  })
})

describe('threadsApi.setCurrentIssue', () => {
  it('corrects the owned frontier without rating or creating a Roll offer', async () => {
    const client = createHttpClientStub()
    client.get.mockResolvedValueOnce({ id: 4, status: 'active' })
      .mockResolvedValueOnce({ issues: [
        { id: 10, issue_number: '1', status: 'read' },
        { id: 11, issue_number: '2', status: 'unread' },
        { id: 12, issue_number: '3', status: 'read' },
        { id: 13, issue_number: '4', status: 'unread' },
      ], next_page_token: null })
      .mockResolvedValueOnce({
        id: 4, title: 'Saga', issues_remaining: 2, queue_position: 5,
        total_issues: 4, next_unread_issue_id: 12, next_unread_issue_number: '3',
        reading_progress: 'in_progress',
      })
    const result = await createThreadsApi(client).setCurrentIssue(4, '3')
    expect(client.post.mock.calls).toEqual([
      ['/v2/issue-read-marker-removals', { issue_ids: [12] }],
      ['/v2/issue-read-markers', { issue_ids: [11] }],
    ])
    expect(result).toMatchObject({ issue_id: 12, issue_number: '3', issues_remaining: 2, queue_position: 5 })
    expect(client.patch).not.toHaveBeenCalled()
  })

  it('does not mutate issues when the owned thread read is denied', async () => {
    const client = createHttpClientStub()
    client.get.mockRejectedValueOnce(new Error('not found'))
    await expect(createThreadsApi(client).setCurrentIssue(4, '3')).rejects.toThrow('not found')
    expect(client.post).not.toHaveBeenCalled()
  })
})

describe('threadsApi.exclude', () => {
  it('excludes a single thread through the v2 queue-exclusions collection (#5933)', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ group: null, excluded_thread_ids: [5] })

    const api = createThreadsApi(client)
    const result = await api.exclude(5)

    expect(client.post).toHaveBeenCalledTimes(1)
    // No `source`: this is the manual, ungrouped form decided in #5931.
    expect(client.post).toHaveBeenCalledWith('/v2/queue-exclusions', { thread_ids: [5] })
    expect(result).toEqual({ group: null, excluded_thread_ids: [5] })
  })
})

describe('threadsApi.restore', () => {
  it('restores a single thread through the v2 restore action (#5933)', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ restored_thread_ids: [5] })

    const api = createThreadsApi(client)
    const result = await api.restore(5)

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/queue-exclusions/restore', { thread_ids: [5] })
    expect(result).toEqual({ restored_thread_ids: [5] })
  })
})

describe('threadsApi.reactivate', () => {
  it('addresses the v2 Thread custom method and sends only the issue count (#5933)', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ id: 3, title: 'Saga' })

    const api = createThreadsApi(client)
    await api.reactivate({ thread_id: 3, issues_to_add: 2 })

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/threads/3:reactivate', { issues_to_add: 2 })
  })
})

describe('dependenciesApi blocking reads (#5976)', () => {
  it('reads single-thread eligibility from the v2 resource', async () => {
    const client = createHttpClientStub()
    client.get.mockResolvedValueOnce({ is_blocked: false, blocking_reasons: [], blocking_dependencies: [] })

    const api = createDependenciesApi(client)
    const result = await api.getBlockingInfo(42)

    expect(client.get).toHaveBeenCalledTimes(1)
    expect(client.get).toHaveBeenCalledWith('/v2/threads/42/eligibility')
    expect(result.is_blocked).toBe(false)
  })

  it('posts batch eligibility explanation to the v2 custom method', async () => {
    const client = createHttpClientStub()
    client.post.mockResolvedValueOnce({ threads: { '1': { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } })

    const api = createDependenciesApi(client)
    await api.getBatchBlockingInfo([1, 2])

    expect(client.post).toHaveBeenCalledTimes(1)
    expect(client.post).toHaveBeenCalledWith('/v2/threads:explainEligibility', { thread_ids: [1, 2] })
  })
})

describe('retired v1 dependency reads (#5979)', () => {
  it('ships no reads against the retired dependency, blocking or connected paths', () => {
    const source = readFileSync(resolve(__dirname, '../services/api-dependencies.ts'), 'utf-8')

    for (const retired of [
      '/v1/threads/${threadId}/dependencies',
      '/v1/threads/${threadId}/issue-dependencies',
      '/v1/threads/${threadId}:getBlockingInfo',
      '/v1/threads:getBlockingInfo',
      '/v1/threads/${threadId}/connected',
    ]) {
      expect(source).not.toContain(retired)
    }
  })

  it('reads every retired shape from its canonical v2 replacement', async () => {
    const client = createHttpClientStub()
    client.get.mockResolvedValue({ blocking_reasons: [], connected_threads: [], issues: [], blocking: [] })
    client.post.mockResolvedValue({ threads: {} })
    const api = createDependenciesApi(client)

    await api.listThreadDependencies(9)
    await api.getBlockingInfo(9)
    await api.getConnectedThreads(9)
    await api.getBatchBlockingInfo([9])
    await createIssueDependenciesApi(client).listForThread(9)

    expect(client.get).toHaveBeenCalledWith('/v2/threads/9/issueDependencies')
    expect(client.get).toHaveBeenCalledWith('/v2/threads/9/dependencies')
    expect(client.get).toHaveBeenCalledWith('/v2/threads/9/eligibility')
    expect(client.get).toHaveBeenCalledWith('/v2/threads/9/connections')
    expect(client.post).toHaveBeenCalledWith('/v2/threads:explainEligibility', { thread_ids: [9] })
  })
})
