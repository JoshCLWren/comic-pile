import { beforeEach, expect, it } from 'vitest'
import { createApiClient, setAccessToken } from '../services/api'
import { createApiServiceSet } from './apiServiceSet'
import { createTransportDouble } from './transportDouble'

const transport = createTransportDouble()
const client = createApiClient(() => transport)

const { get, post, put } = transport
const del = transport.delete
const patch = transport.patch

const {
  authApi,
  bugReportsApi,
  creatorsApi,
  dependenciesApi,
  migrationApi,
  preferencesApi,
  queueApi,
  rollApi,
  sessionApi,
  threadsApi,
  undoApi,
} = createApiServiceSet(client)

// SAFETY: transport.interceptors.request.use is a vi.fn(); first call's first arg is the request interceptor with expected signature.
const requestInterceptor = transport.interceptors.request.use.mock.calls[0][0] as (
  config: { method?: string; url?: string; headers?: Record<string, string> }
) => Promise<{ method?: string; url?: string; headers?: Record<string, string> }>
// SAFETY: transport.interceptors.response.use is a vi.fn(); first call's second arg is the response interceptor with expected signature.
const responseInterceptor = transport.interceptors.response.use.mock.calls[0][1] as (
  error: { config: { url: string; headers?: Record<string, string>; skipAuthRedirect?: boolean }; response: { status: number } },
) => Promise<Record<string, string | number | boolean | null>>
// SAFETY: transport.interceptors.response.use is a vi.fn(); first call's first arg is the success interceptor with expected signature.
const responseSuccessInterceptor = transport.interceptors.response.use.mock.calls[0][0] as (
  response: { data: { ok?: boolean } },
) => { ok?: boolean }

beforeEach(() => {
  get.mockReset()
  post.mockReset()
  put.mockReset()
  del.mockReset()
  patch.mockReset()
  get.mockResolvedValue({})
  post.mockResolvedValue({})
  put.mockResolvedValue({})
  del.mockResolvedValue({})
  patch.mockResolvedValue({})
  transport.request.mockReset()
  setAccessToken(null)
  document.cookie = 'csrf_token=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
})

it('refreshes and retries a request after an expired access token', async () => {
  post.mockResolvedValue({ access_token: 'refreshed-token' })
  transport.request.mockResolvedValue({ refreshed: true })

  const originalRequest = { url: '/v2/threads/42/readingOrders', headers: {} }
  const result = await responseInterceptor({ config: originalRequest, response: { status: 401 } })

  expect(post).toHaveBeenCalledWith('/v2/auth/refresh')
  expect(transport.request).toHaveBeenCalledWith({
    ...originalRequest,
    _retry: true,
    headers: { Authorization: 'Bearer refreshed-token' },
  })
  expect(result).toEqual({ refreshed: true })
})

it('calls thread endpoints with expected paths', async () => {
  await threadsApi.list()
  await threadsApi.list({ search: 'bat' })
  await threadsApi.get(9)

  expect(get).toHaveBeenCalledWith('/v2/threads', { params: undefined })
  expect(get).toHaveBeenCalledWith('/v2/threads', { params: { search: 'bat' } })
  expect(get).toHaveBeenCalledWith('/v2/threads/9')
})

it('calls the finished-series endpoint with expected paths', async () => {
  await threadsApi.listCompleted()
  await threadsApi.listCompleted('saga', 'created', 'page-2', 25)

  expect(get).toHaveBeenCalledWith('/v2/threads', {
    params: { collection: 'completed' },
  })
  expect(get).toHaveBeenCalledWith('/v2/threads', {
    params: { collection: 'completed', search: 'saga', sort: 'created', page_size: 25, page_token: 'page-2' },
  })
})

it('calls the excluded-library endpoint with expected paths', async () => {
  await threadsApi.listExcluded()
  await threadsApi.listExcluded('saga', 'created', 'page-2', 25)

  expect(get).toHaveBeenCalledWith('/v2/threads', {
    params: { collection: 'excluded' },
  })
  expect(get).toHaveBeenCalledWith('/v2/threads', {
    params: { collection: 'excluded', search: 'saga', sort: 'created', page_size: 25, page_token: 'page-2' },
  })
})

it('keeps queue removal and restore on the canonical v2 resources (#5933)', async () => {
  await threadsApi.exclude(5)
  await threadsApi.restore(5)

  // Both are single-thread calls on the v2 collection, so the manual exclusion
  // carries no `source` provenance and stays outside any exclusion group.
  expect(post).toHaveBeenCalledWith('/v2/queue-exclusions', { thread_ids: [5] })
  expect(post).toHaveBeenCalledWith('/v2/queue-exclusions/restore', { thread_ids: [5] })
})

it('calls bulk exclusion and exclusion-group restore endpoints', async () => {
  await threadsApi.bulkExclude({ thread_ids: [1, 2], source: 'manual' })
  await threadsApi.bulkRestore([1, 2])
  await threadsApi.restoreExclusionGroup(9)

  expect(post).toHaveBeenCalledWith('/v2/queue-exclusions', { thread_ids: [1, 2], source: 'manual' })
  expect(post).toHaveBeenCalledWith('/v2/queue-exclusions/restore', { thread_ids: [1, 2] })
  expect(post).toHaveBeenCalledWith('/v2/queue-exclusion-groups/9/restore')
})

it('normalizes missing exclusion status arrays', async () => {
  post.mockResolvedValueOnce({})
  const result = await threadsApi.checkExcludedStatus([3, 4])

  expect(post).toHaveBeenCalledWith('/v2/queue-exclusions/status:check', { thread_ids: [3, 4] })
  expect(result).toEqual({ excluded_thread_ids: [], active_thread_ids: [] })
})

it('reactivates a completed series through the v2 Thread custom method (#5933)', async () => {
  await threadsApi.reactivate({ thread_id: 7, issues_to_add: 3 })

  // The series id is the resource path segment; only the bounded new-issue
  // count travels in the body (#5932).
  expect(post).toHaveBeenCalledWith('/v2/threads/7:reactivate', { issues_to_add: 3 })
})

it('calls queue resource endpoints with expected paths', async () => {
  await queueApi.moveToPosition(3, 2)
  await queueApi.moveToFront(4)
  await queueApi.moveToBack(5)
  await queueApi.shuffle('shuffle-key-1')

  expect(patch).toHaveBeenCalledWith('/v2/queue-entries/3', { position: 2 })
  expect(patch).toHaveBeenCalledWith('/v2/queue-entries/4', { position: 1 })
  expect(patch).toHaveBeenCalledWith('/v2/queue-entries/5', { position: 2147483647 })
  expect(post).toHaveBeenCalledWith('/v2/queue-orders', { idempotency_key: 'shuffle-key-1' })
})

it('calls dependency endpoints with expected paths', async () => {
  await dependenciesApi.listBlockedThreadIds()
  await dependenciesApi.listThreadDependencies(11)
  await dependenciesApi.getBlockingInfo(12)
  await dependenciesApi.createDependency({ sourceId: 1, targetId: 2 })
  await dependenciesApi.deleteDependency(7)

  expect(get).toHaveBeenCalledWith('/v2/dependencies/blocked')
  expect(get).toHaveBeenCalledWith('/v2/threads/11/dependencies')
  expect(post).toHaveBeenCalledWith('/v1/threads/12:getBlockingInfo')
  expect(post).toHaveBeenCalledWith('/v2/dependencies/', {
    source_type: 'thread',
    source_id: 1,
    target_type: 'thread',
    target_id: 2,
  })
  expect(del).toHaveBeenCalledWith('/v2/dependencies/7')
})

it('calls every remaining API resource endpoint', async () => {
  await threadsApi.list(undefined, 'next')
  await threadsApi.create({ title: 'T', issues_remaining: 1 })
  await threadsApi.update(1, { title: 'Updated' })
  await threadsApi.delete(1)
  await threadsApi.reactivate({ thread_id: 1, issues_to_add: 2 })
  await threadsApi.listStale()
  await threadsApi.listStale(7)
  await rollApi.roll()
  await rollApi.dismissPending()
  await rollApi.reroll()
  await rollApi.setDie(6)
  await sessionApi.getDetails('2')
  await sessionApi.getSnapshots(2)
  await undoApi.undo(1, 'snap')
  await undoApi.listSnapshots(1)
  await dependenciesApi.getIssueDependencies(2)
  await dependenciesApi.getConnectedThreads(1)
  await dependenciesApi.updateDependency(3, null)
  // The migration composes scoped v2 resources (#5707), so the persisted issue
  // list it reads before marking progress must answer like the real endpoint.
  get.mockResolvedValueOnce({
    issues: [
      { id: 11, thread_id: 1, issue_number: '1', status: 'unread' },
      { id: 12, thread_id: 1, issue_number: '2', status: 'read' },
    ],
    next_page_token: null,
  })
  await migrationApi.migrateThread(1, { last_issue_read: 2, total_issues: 3 })
  await bugReportsApi.create({ title: 'Bug', description: 'Description', diagnostics: {} })
  await preferencesApi.get()
  await preferencesApi.patch({})
  await authApi.forgotPassword({ email: 'reader@example.com' })
  await authApi.resetPassword({ token: 'single-use', new_password: 'hunter2-hunter2' })
  expect(post).toHaveBeenCalledWith('/v2/threads/1/issues', { issue_range: '1-3' })
  expect(get).toHaveBeenCalledWith('/v2/threads/1/issues', {
    params: { page_size: 100, page_token: undefined },
  })
  expect(post).toHaveBeenCalledWith('/v2/issue-read-markers', { issue_ids: [11] })
  expect(post).toHaveBeenCalledWith('/v2/bugReports', { title: 'Bug', description: 'Description', diagnostics: {} })
  expect(get).toHaveBeenCalledWith('/v2/users/me/preferences', undefined)
  expect(patch).toHaveBeenCalledWith('/v2/users/me/preferences', {})
  expect(post).toHaveBeenCalledWith('/v2/auth/forgot-password', { email: 'reader@example.com' })
  expect(post).toHaveBeenCalledWith('/v2/auth/reset-password', { token: 'single-use', new_password: 'hunter2-hunter2' })
})


it('uses only v2 session detail/snapshot paths and v2 undo paths', async () => {
  await sessionApi.getDetails(7)
  await sessionApi.getSnapshots(7)
  await undoApi.undo(7, 3)
  await undoApi.listSnapshots(7)

  expect(get).toHaveBeenCalledWith('/v2/readingSessions/7/details')
  expect(get).toHaveBeenCalledWith('/v2/readingSessions/7/snapshots')
  expect(post).toHaveBeenCalledWith('/v2/undo/7/snapshots/3/restore')
  expect(get).toHaveBeenCalledWith('/v2/undo/7/snapshots')
  expect(get.mock.calls.map(([url]) => String(url)).join(' ')).not.toContain('/v1/sessions')
})

it('uses the canonical event-derived session list/get and drops v1 lifecycle reads (#5708, #4343)', async () => {
  expect(sessionApi).toHaveProperty('list')
  expect(sessionApi).toHaveProperty('get')
  expect(sessionApi).not.toHaveProperty('getCurrent')
  expect(sessionApi).not.toHaveProperty('restoreSessionStart')

  await sessionApi.list()
  await sessionApi.get(7)
  expect(get).toHaveBeenCalledWith('/v2/readingSessions', { params: { page_size: 50 } })
  expect(get).toHaveBeenCalledWith('/v2/readingSessions/7')
})

it('adds auth and csrf headers to mutating requests', async () => {
  setAccessToken('access-token')
  document.cookie = 'csrf_token=cookie-token; path=/'

  const config = await requestInterceptor({
    method: 'post',
    url: '/threads/',
    headers: {},
  })

  expect(config.headers).toEqual({
    Authorization: 'Bearer access-token',
    'X-CSRF-Token': 'cookie-token',
  })
  expect(get).not.toHaveBeenCalled()
})

it('handles request defaults and issue dependency payloads', async () => {
  const config = await requestInterceptor({})
  expect(config.headers).toEqual({})
  await dependenciesApi.createDependency({
    sourceType: 'issue', sourceId: 8, targetType: 'issue', targetId: 9,
  })
  expect(post).toHaveBeenCalledWith('/v2/dependencies/', {
    source_type: 'issue', source_id: 8, target_type: 'issue', target_id: 9,
  })
  await sessionApi.getDetails(7)
  expect(get).toHaveBeenCalledWith('/v2/readingSessions/7/details')
})

it('handles missing request URLs and cookies while sharing csrf bootstrap work', async () => {
  document.cookie = 'unrelated=value; path=/'
  let resolveCsrf: (value: { csrf_token: string }) => void = () => {}
  get.mockImplementationOnce(() => new Promise((resolve) => { resolveCsrf = resolve }))

  const first = requestInterceptor({ method: 'post', headers: {} })
  const second = requestInterceptor({ method: 'post', headers: {} })
  await Promise.resolve()
  resolveCsrf({ csrf_token: 'shared-csrf' })

  await expect(first).resolves.toEqual(expect.objectContaining({
    headers: { 'X-CSRF-Token': 'shared-csrf' },
  }))
  await expect(second).resolves.toEqual(expect.objectContaining({
    headers: { 'X-CSRF-Token': 'shared-csrf' },
  }))
  expect(get).toHaveBeenCalledTimes(1)
})

it('does not attach csrf to safe or exempt requests', async () => {
  setAccessToken(null)
  const getConfig = await requestInterceptor({ method: 'get', url: '/threads/', headers: {} })
  expect(getConfig.headers).toEqual({})
  const loginConfig = await requestInterceptor({ method: 'post', url: '/v2/auth/login', headers: {} })
  expect(loginConfig.headers).toEqual({})
  expect(get).not.toHaveBeenCalled()
})

it('bootstraps a csrf token before protected requests when the cookie is missing', async () => {
  get.mockResolvedValue({ csrf_token: 'fresh-token' })

  const config = await requestInterceptor({
    method: 'delete',
    url: '/threads/9',
    headers: {},
  })

  expect(get).toHaveBeenCalledWith('/v2/auth/csrf', { skipAuthRedirect: true })
  expect(config.headers).toEqual({ 'X-CSRF-Token': 'fresh-token' })
})

it('handles response success, network errors, validation errors, and auth errors', async () => {
  const success = await responseSuccessInterceptor({ data: { ok: true } })
  expect(success).toEqual({ ok: true })
  // SAFETY: test passes minimal error shapes matching responseInterceptor's expected input; as never bypasses strict type for test fixtures.
  const networkError = Object.assign(new Error('Network error'), { config: { url: '/x' } })
  // SAFETY: this deliberately response-less Axios transport failure exercises the network branch.
  await expect(responseInterceptor(networkError as never)).rejects.toBe(networkError)
  // SAFETY: test passes minimal error shapes matching responseInterceptor's expected input; as never bypasses strict type for test fixtures.
  await expect(responseInterceptor({ config: { url: '/x' }, response: { status: 400 } } as never)).rejects.toEqual(expect.objectContaining({ response: { status: 400 } }))
  // SAFETY: test passes minimal error shapes matching responseInterceptor's expected input; as never bypasses strict type for test fixtures.
  await expect(responseInterceptor({ config: {}, response: { status: 500 } } as never)).rejects.toEqual(expect.objectContaining({ response: { status: 500 } }))
  await expect(responseInterceptor({ config: { url: '/v2/auth/login' }, response: { status: 401 } })).rejects.toEqual(expect.objectContaining({ response: { status: 401 } }))
  // SAFETY: test passes minimal error shapes matching responseInterceptor's expected input; as never bypasses strict type for test fixtures.
  await expect(responseInterceptor({ config: { url: '/x', _retry: true } as never, response: { status: 401 } })).rejects.toEqual(expect.objectContaining({ response: { status: 401 } }))
})

it('refreshes when FastAPI rejects a request without a bearer header', async () => {
  post.mockResolvedValue({ access_token: 'refreshed-token' })
  transport.request.mockResolvedValue({ authenticated: true })

  // SAFETY: test passes minimal error shape matching responseInterceptor's expected input; as never bypasses strict type for test fixtures.
  const result = responseInterceptor({
    config: { url: '/v2/auth/me', headers: {} },
    response: { status: 403, data: { detail: 'Not authenticated' } },
  } as never)

  await expect(result).resolves.toEqual({ authenticated: true })
  expect(post).toHaveBeenCalledWith('/v2/auth/refresh')
  expect(transport.request).toHaveBeenCalledWith(expect.objectContaining({
    url: '/v2/auth/me',
    _retry: true,
    headers: { Authorization: 'Bearer refreshed-token' },
  }))
})

it('does not refresh for unrelated forbidden responses', async () => {
  // SAFETY: test passes minimal error shape matching responseInterceptor's expected input; as never bypasses strict type for test fixtures.
  await expect(responseInterceptor({
    config: { url: '/threads/1' },
    response: { status: 403, data: { detail: 'Forbidden' } },
  } as never)).rejects.toEqual(expect.objectContaining({
    response: expect.objectContaining({ status: 403 }),
  }))
  expect(post).not.toHaveBeenCalled()
})

it('rejects a failed token refresh without retrying the original request', async () => {
  post.mockRejectedValueOnce(new Error('refresh failed'))
  await expect(responseInterceptor({ config: { url: '/threads/1' }, response: { status: 401 } })).rejects.toThrow('refresh failed')
  expect(transport.request).not.toHaveBeenCalled()
})

it('redirects to login when the refresh endpoint itself returns unauthorized', async () => {
  window.history.pushState({}, '', '/queue')
  await expect(responseInterceptor({
    config: { url: '/v2/auth/refresh' },
    response: { status: 401 },
  })).rejects.toEqual(expect.objectContaining({ response: { status: 401 } }))
  window.history.pushState({}, '', '/')
})

it('queues concurrent unauthorized requests behind a single refresh', async () => {
  let resolveRefresh: (value: { access_token: string }) => void = () => {}
  post.mockImplementationOnce(() => new Promise((resolve) => { resolveRefresh = resolve }))
  transport.request.mockResolvedValue({ ok: true })

  const first = responseInterceptor({ config: { url: '/threads/1' }, response: { status: 401 } })
  const second = responseInterceptor({ config: { url: '/threads/2' }, response: { status: 401 } })
  await Promise.resolve()
  resolveRefresh({ access_token: 'shared-token' })
  await expect(first).resolves.toEqual({ ok: true })
  await expect(second).resolves.toEqual({ ok: true })
  expect(post).toHaveBeenCalledTimes(1)
  expect(transport.request).toHaveBeenCalledWith(expect.objectContaining({
    url: '/threads/2',
    headers: { Authorization: 'Bearer shared-token' },
  }))
})

it('covers csrf fallback, redirect guards, and queued refresh rejection', async () => {
  setAccessToken('token')
  document.cookie = 'csrf_token=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/'
  get.mockResolvedValue({ csrf_token: undefined })
  const config = await requestInterceptor({ method: 'put', url: '/threads/1', headers: {} })
  expect(config.headers).toEqual({ Authorization: 'Bearer token' })
  expect(get).toHaveBeenCalledWith('/v2/auth/csrf', { skipAuthRedirect: true })

  window.history.pushState({}, '', '/login')
  await expect(responseInterceptor({ config: { url: '/v2/auth/refresh' }, response: { status: 401 } })).rejects.toBeDefined()
  setAccessToken('token')
  window.history.pushState({}, '', '/queue')

  let rejectRefresh: (reason: Error) => void = () => {}
  post.mockImplementationOnce(() => new Promise((_resolve, reject) => { rejectRefresh = reject }))
  const first = responseInterceptor({ config: { url: '/threads/first' }, response: { status: 401 } })
  const second = responseInterceptor({ config: { url: '/threads/second' }, response: { status: 401 } })
  await Promise.resolve()
  rejectRefresh(Object.assign(new Error('refresh unauthorized'), { response: { status: 401 } }))
  await expect(first).rejects.toThrow('refresh unauthorized')
  await expect(second).rejects.toEqual(expect.objectContaining({ response: { status: 401 } }))
})

it('preserves queued request headers and avoids redirecting skipped refresh failures', async () => {
  let resolveRefresh: (value: { access_token: string }) => void = () => {}
  post.mockImplementationOnce(() => new Promise((resolve) => { resolveRefresh = resolve }))
  transport.request.mockResolvedValue({ ok: true })

  const first = responseInterceptor({ config: { url: '/threads/first' }, response: { status: 401 } })
  const second = responseInterceptor({
    config: { url: '/threads/second', headers: {} },
    response: { status: 401 },
  })
  await Promise.resolve()
  resolveRefresh({ access_token: 'queued-token' })
  await expect(first).resolves.toEqual({ ok: true })
  await expect(second).resolves.toEqual({ ok: true })
  expect(transport.request).toHaveBeenCalledWith(expect.objectContaining({
    url: '/threads/second',
    headers: { Authorization: 'Bearer queued-token' },
  }))

  post.mockRejectedValueOnce(Object.assign(new Error('skipped refresh'), { response: { status: 503 } }))
  await expect(responseInterceptor({
    config: { url: '/threads/3', skipAuthRedirect: true },
    response: { status: 401 },
  })).rejects.toThrow('skipped refresh')
})

it('builds bounded creator detail requests with canonical encoded keys', async () => {
  await creatorsApi.getDetail('creator:7')
  await creatorsApi.getDetail('creator:8', { limit: 50 })
  await creatorsApi.getDetail('creator:9', { limit: 50, offset: 25 })
  await creatorsApi.getDetail('creator:10', { offset: 0 })

  expect(get).toHaveBeenCalledWith('/v2/creators/creator%3A7', { params: {}, skipAuthRedirect: true })
  expect(get).toHaveBeenCalledWith('/v2/creators/creator%3A8', { params: { limit: 50 }, skipAuthRedirect: true })
  expect(get).toHaveBeenCalledWith('/v2/creators/creator%3A9', { params: { limit: 50, offset: 25 }, skipAuthRedirect: true })
  expect(get).toHaveBeenCalledWith('/v2/creators/creator%3A10', { params: {}, skipAuthRedirect: true })
})
