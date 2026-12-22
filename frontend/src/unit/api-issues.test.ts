import { beforeEach, expect, it } from 'vitest'

import { THREAD_ISSUES_PAGE_SIZE } from '../hooks/useThreadIssues'
import { createIssuesApi, setThreadCurrentIssue } from '../services/api-issues'
import { createHttpClientStub } from './httpClientStub'

const client = createHttpClientStub()
const issuesApi = createIssuesApi(client)

beforeEach(() => {
  client.get.mockReset()
  client.post.mockReset()
  client.patch.mockReset()
  client.delete.mockReset()
  client.post.mockResolvedValue({})
})

it('migrates a thread through scoped v2 issue resources', async () => {
  const issues = Array.from({ length: 12 }, (_, index) => ({
    id: index + 100,
    issue_number: String(index + 1),
    status: 'unread',
  }))
  client.post.mockResolvedValueOnce({ issues, next_page_token: null })
  const updatedThread = {
    id: 42,
    total_issues: 12,
    issues_remaining: 5,
    reading_progress: 'in_progress',
    queue_position: 3,
    next_unread_issue_id: issues[7].id,
  }
  client.get.mockResolvedValueOnce({ issues, next_page_token: null }).mockResolvedValueOnce(updatedThread)

  const thread = await issuesApi.migrateThread(42, 7, 12)

  expect(client.post).toHaveBeenNthCalledWith(1, '/v2/threads/42/issues', {
    issue_range: '1-12',
  })
  expect(client.post).toHaveBeenNthCalledWith(2, '/v2/issue-read-markers', {
    issue_ids: issues.slice(0, 7).map((issue) => issue.id),
  })
  expect(client.get).toHaveBeenCalledWith('/v2/threads/42', {})
  // Reading progress, queue position and next-unread state come from the
  // server-owned v2 writes; the client never stores its own pointer.
  expect(thread).toEqual(updatedThread)
  expect(thread.issues_remaining).toBe(5)
  expect(thread.reading_progress).toBe('in_progress')
  expect(thread.queue_position).toBe(3)
  expect(thread.next_unread_issue_id).toBe(issues[7].id)
})

it('leaves rating and Roll state to their own v2 resources', async () => {
  const issues = Array.from({ length: 3 }, (_, index) => ({ id: index + 1, status: 'unread' }))
  client.post.mockResolvedValueOnce({ issues, next_page_token: null })
  client.get.mockResolvedValueOnce({ issues, next_page_token: null })

  await issuesApi.migrateThread(42, 2, 3)

  // Migration only creates issues and marks progress. It never rates an issue,
  // never steps the die, and never writes pending/current-issue state.
  expect(client.post.mock.calls.map((call) => call[0])).toEqual([
    '/v2/threads/42/issues',
    '/v2/issue-read-markers',
  ])
  expect(client.put).not.toHaveBeenCalled()
  expect(client.patch).not.toHaveBeenCalled()
  expect(client.delete).not.toHaveBeenCalled()
  // Cross-account denial for both v2 writes is DB-backed in Rust:
  // issue_create_preview_http.rs::foreign_reader_cannot_preview_or_create_thread
  // and issue_read_state_v2_http.rs::bulk_mark_read_is_atomic_and_records_one_event_per_entry
  // both assert 404 for a foreign-owned id with no state change.
})

it('chunks bulk read markers at 100 issues without per-issue requests', async () => {
  const issues = Array.from({ length: 205 }, (_, index) => ({ id: index + 1, status: 'unread' }))
  client.post.mockResolvedValueOnce({ issues, next_page_token: null })
  client.get.mockResolvedValueOnce({ issues: issues.slice(0, 100), next_page_token: '100' })
    .mockResolvedValueOnce({ issues: issues.slice(100, 200), next_page_token: '200' })
    .mockResolvedValueOnce({ issues: issues.slice(200), next_page_token: null })

  await issuesApi.migrateThread(9, 205, 205)

  expect(client.post).toHaveBeenCalledTimes(4)
  expect(client.post).toHaveBeenNthCalledWith(2, '/v2/issue-read-markers', {
    issue_ids: issues.slice(0, 100).map((issue) => issue.id),
  })
  expect(client.post).toHaveBeenNthCalledWith(3, '/v2/issue-read-markers', {
    issue_ids: issues.slice(100, 200).map((issue) => issue.id),
  })
  expect(client.post).toHaveBeenNthCalledWith(4, '/v2/issue-read-markers', {
    issue_ids: issues.slice(200, 205).map((issue) => issue.id),
  })
})

it('splits large migrations into server-bounded create ranges', async () => {
  const first = Array.from({ length: 1000 }, (_, index) => ({ id: index + 1, status: 'unread' }))
  const second = Array.from({ length: 205 }, (_, index) => ({ id: index + 1001, status: 'unread' }))
  client.post
    .mockResolvedValueOnce({ issues: first, next_page_token: null })
    .mockResolvedValueOnce({ issues: second, next_page_token: null })

  const allIssues = [...first, ...second]
  for (let offset = 0; offset < allIssues.length; offset += THREAD_ISSUES_PAGE_SIZE) {
    client.get.mockResolvedValueOnce({
      issues: allIssues.slice(offset, offset + THREAD_ISSUES_PAGE_SIZE),
      next_page_token: offset + THREAD_ISSUES_PAGE_SIZE < allIssues.length ? String(offset + THREAD_ISSUES_PAGE_SIZE) : null,
    })
  }
  await issuesApi.migrateThread(42, 1205, 1205)

  // The v2 create endpoint caps one issue range at 1,000, while the retired
  // one-shot v1 action accepted up to 10,000; keep the supported range without
  // sending an oversized range the Rust handler would reject.
  expect(client.post).toHaveBeenNthCalledWith(1, '/v2/threads/42/issues', {
    issue_range: '1-1000',
  })
  expect(client.post).toHaveBeenNthCalledWith(2, '/v2/threads/42/issues', {
    issue_range: '1001-1205',
  })
  expect(client.post).toHaveBeenCalledTimes(15) // 2 creates + 13 bulk read-marker posts
  expect(client.post).toHaveBeenNthCalledWith(15, '/v2/issue-read-markers', {
    issue_ids: second.slice(200).map((issue) => issue.id),
  })
  expect(client.get).toHaveBeenCalledWith('/v2/threads/42', {})
})

it('rejects unbounded migration input before making any request', async () => {
  await expect(issuesApi.migrateThread(42, 2, 10_001)).rejects.toThrow(/Invalid migration values/)
  await expect(issuesApi.migrateThread(42, -1, 10)).rejects.toThrow(/Invalid migration values/)
  await expect(issuesApi.migrateThread(42, 11, 10)).rejects.toThrow(/Invalid migration values/)
  expect(client.post).not.toHaveBeenCalled()
  expect(client.get).not.toHaveBeenCalled()
})

it('propagates an ownership denial without later progress writes', async () => {
  const denial = new Error('Thread not found')
  client.post.mockRejectedValueOnce(denial)

  await expect(issuesApi.migrateThread(42, 5, 10)).rejects.toBe(denial)

  expect(client.post).toHaveBeenCalledTimes(1)
  expect(client.get).not.toHaveBeenCalled()
})

it('resumes a partial migration without marking already-read issues again', async () => {
  const rows = Array.from({ length: 205 }, (_, index) => ({
    id: index + 1, status: 'unread',
  }))
  const mockPages = () => {
    for (let offset = 0; offset < rows.length; offset += THREAD_ISSUES_PAGE_SIZE) {
      client.get.mockResolvedValueOnce({
        issues: rows.slice(offset, offset + THREAD_ISSUES_PAGE_SIZE),
        next_page_token: offset + THREAD_ISSUES_PAGE_SIZE < rows.length ? String(offset + THREAD_ISSUES_PAGE_SIZE) : null,
      })
    }
  }
  mockPages()
  client.post.mockResolvedValueOnce({ issues: rows })
    .mockResolvedValueOnce({}).mockRejectedValueOnce(new Error('lost connection'))
  await expect(issuesApi.migrateThread(42, 205, 205)).rejects.toThrow('lost connection')
  for (const row of rows.slice(0, 100)) row.status = 'read'
  client.post.mockClear()
  client.post.mockResolvedValueOnce({ issues: [] })
  mockPages()
  client.get.mockResolvedValueOnce({ id: 42, issues_remaining: 0 })
  await issuesApi.migrateThread(42, 205, 205)
  expect(client.post).toHaveBeenCalledTimes(3)
  expect(client.post).toHaveBeenNthCalledWith(2, '/v2/issue-read-markers', {
    issue_ids: rows.slice(100, 200).map((row) => row.id),
  })
  expect(client.post).toHaveBeenNthCalledWith(3, '/v2/issue-read-markers', {
    issue_ids: rows.slice(200).map((row) => row.id),
  })
})

it('does not mark a partial collection when the server repeats a cursor', async () => {
  client.get.mockResolvedValueOnce({ issues: [{ id: 1, status: 'unread' }], next_page_token: 'loop' })
    .mockResolvedValueOnce({ issues: [{ id: 2, status: 'unread' }], next_page_token: 'loop' })
  await expect(issuesApi.migrateThread(42, 2, 3)).rejects.toThrow('complete issue list')
  expect(client.post).toHaveBeenCalledTimes(1)
})

it('does not mark a truncated frontier', async () => {
  client.get.mockResolvedValueOnce({ issues: [{ id: 1, status: 'unread' }], next_page_token: null })
  await expect(issuesApi.migrateThread(42, 2, 3)).rejects.toThrow('migration reading progress')
  expect(client.post).toHaveBeenCalledTimes(1)
})

it('sends a single-issue on-sale date on create and edits it by canonical id', async () => {
  client.post.mockResolvedValueOnce({
    issues: [{ id: 5, issue_number: '1', status: 'unread' }],
    total_count: 1,
    page_size: 1,
    next_page_token: null,
  })

  await issuesApi.create(42, '1', { on_sale_date: '2026-12-16' })

  expect(client.post).toHaveBeenCalledWith('/v2/threads/42/issues', {
    issue_range: '1',
    on_sale_date: '2026-12-16',
  })

  client.patch
    .mockResolvedValueOnce({ issue_id: 5, on_sale_date: '2026-12-23' })
    .mockResolvedValueOnce({ issue_id: 5, on_sale_date: null })

  await expect(issuesApi.onSaleDate(5, '2026-12-23')).resolves.toEqual({
    issue_id: 5,
    on_sale_date: '2026-12-23',
  })
  await expect(issuesApi.onSaleDate(5, null)).resolves.toEqual({
    issue_id: 5,
    on_sale_date: null,
  })
  expect(client.patch).toHaveBeenNthCalledWith(1, '/v2/issues/5/onSaleDate', {
    on_sale_date: '2026-12-23',
  })
  expect(client.patch).toHaveBeenNthCalledWith(2, '/v2/issues/5/onSaleDate', {
    on_sale_date: null,
  })
})

it('stops a current-issue correction if clearing the target read marker fails', async () => {
  const denial = new Error('Issue not found')
  client.get
    .mockResolvedValueOnce({ id: 42, status: 'active' })
    .mockResolvedValueOnce({
      issues: [
        { id: 5, issue_number: '1', status: 'unread' },
        { id: 8, issue_number: '2', status: 'read' },
      ],
      next_page_token: null,
    })
  client.post.mockRejectedValueOnce(denial)

  await expect(setThreadCurrentIssue(client, 42, '2')).rejects.toBe(denial)

  expect(client.post).toHaveBeenCalledTimes(1)
  expect(client.post).toHaveBeenCalledWith('/v2/issue-read-marker-removals', {
    issue_ids: [8],
  })
  expect(client.get).toHaveBeenCalledTimes(2)
})
