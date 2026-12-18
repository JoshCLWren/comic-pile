import { QueryClient } from '@tanstack/react-query'
import axios, { AxiosError, type AxiosAdapter } from 'axios'
import { afterEach, beforeEach, expect, expectTypeOf, it } from 'vitest'
import type { components } from '../generated/openapi'
import { resolveSnoozedSeriesCovers } from '../pages/RollPage/resolveSnoozedSeriesCovers'
import api, { setAccessToken } from '../services/api'
import { threadsApi } from '../services/api-threads'
import { typedOperation, type OperationError } from '../services/typedOperation'
import { installNetworkLedger, type HandlerMap, type NetworkLedger } from '../test/network-budget/requestLedger'

const batch = '/api/v2/threads:batchGet'
const creators = '/api/v2/creators/{creator_key}'
const search = '/api/v2/reading-lists/issue-candidates'
const compare = '/api/v2/cblSources:compare'
const original = api.defaults.adapter
let handlers: HandlerMap
let ledger: NetworkLedger

beforeEach(() => {
  setAccessToken('reader')
  document.cookie = 'csrf_token=proof; path=/'
  handlers = {}
  ledger = installNetworkLedger(api, { handlers })
})

afterEach(() => {
  api.defaults.adapter = original
  document.cookie = 'csrf_token=; Max-Age=0; path=/'
  setAccessToken(null)
  expect(ledger.unhandled()).toEqual([])
})

it('ties the verb, parameters, body, and response to a generated operation', () => {
  // These calls are compiled by the test typecheck, never sent.
  const compileOnly = () => {
    const result = typedOperation(api, 'post', batch, { body: { thread_ids: [1] } })
    expectTypeOf(result).toEqualTypeOf<Promise<components['schemas']['ThreadSummaryBatchResponse']>>()
    // @ts-expect-error batchGet is not a read verb
    typedOperation(api, 'get', batch, {})
    // @ts-expect-error the path must exist in the document
    typedOperation(api, 'post', '/api/v2/threads:madeUp', {})
    // @ts-expect-error the request body is required
    typedOperation(api, 'post', batch, {})
    // @ts-expect-error summaries take numeric identifiers
    typedOperation(api, 'post', batch, { body: { thread_ids: ['3'] } })
    // @ts-expect-error required creator path parameter missing
    typedOperation(api, 'get', creators, {})
    // @ts-expect-error creator keys are strings
    typedOperation(api, 'get', creators, { path: { creator_key: 4 } })
    // @ts-expect-error query parameter type comes from the specific operation
    typedOperation(api, 'get', search, { query: { limit: '1' } })
    // @ts-expect-error no custom header is declared for batchGet
    typedOperation(api, 'post', batch, { body: { thread_ids: [1] }, header: { x: 'x' } })
    // @ts-expect-error a body is not accepted by the search operation
    typedOperation(api, 'get', search, { body: { thread_ids: [1] } })
    const exported = typedOperation(api, 'get', '/api/v2/reading-lists/{list_id}/export', {
      path: { list_id: 9 },
      config: { responseType: 'text' },
    })
    expectTypeOf(exported).toEqualTypeOf<Promise<string>>()
  }
  expectTypeOf(compileOnly).returns.toBeVoid()
})

it('resolves cold shelf entries in one bounded pilot request, retaining order and null covers', async () => {
  handlers[`POST ${batch}`] = () => ({ data: { threads: [
    { id: 200, title: 'Saga', series_cover_image_url: null },
    { id: 2, title: 'Alpha Flight', series_cover_image_url: 'https://example.org/2.jpg' },
  ] } })
  const ids = Array.from({ length: 201 }, (_, index) => index + 1)
  const result = await resolveSnoozedSeriesCovers([...ids, 2], new QueryClient())
  expect(ledger.requests()).toMatchObject([{
    method: 'POST', path: batch, authenticated: true, body: JSON.stringify({ thread_ids: ids.slice(1) }),
  }])
  expect(result).toEqual({
    200: { title: 'Saga', coverUrl: null },
    2: { title: 'Alpha Flight', coverUrl: 'https://example.org/2.jpg' },
  })
})

it('encodes path segments once, sends queries on reads and mutations, and keeps their JSON bodies', async () => {
  handlers['GET /api/v2/creators/A%2FB%20%3F%23%25'] = () => ({ data: {} })
  handlers[`POST ${compare}`] = () => ({ data: {} })
  await typedOperation(api, 'get', creators, { path: { creator_key: 'A/B ?#%' }, query: { offset: 0 } })
  const body = { comicvine_issue_ids: ['1', '2'] }
  await typedOperation(api, 'post', compare, { query: { limit: '3' }, body })
  expect(ledger.requests()).toMatchObject([
    { path: '/api/v2/creators/A%2FB%20%3F%23%25', query: { offset: ['0'] } },
    { path: compare, query: { limit: ['3'] }, body: JSON.stringify(body) },
  ])
})

it('does not require a JSON body for a 204 and forwards mutation CSRF headers', async () => {
  api.defaults.adapter = async config => {
    expect(config.url).toBe('/v2/issues/42/read-markers')
    expect(config.method).toBe('delete')
    expect(config.headers.get('X-CSRF-Token')).toBe('proof')
    return { status: 204, statusText: 'No Content', data: undefined, headers: {}, config }
  }
  const result = typedOperation(api, 'delete', '/api/v2/issues/{issue_id}/read-markers', {
    path: { issue_id: 42 },
  })
  expectTypeOf(result).toEqualTypeOf<Promise<void>>()
  await expect(result).resolves.toBeUndefined()
})

it('preserves the original Axios error, including validation details and status', async () => {
  type SearchError = OperationError<'get', typeof search>
  expectTypeOf<SearchError>().toEqualTypeOf<components['schemas']['ValidationErrorResponse'] | void>()
  const data = { detail: [{ type: 'range', loc: ['query', 'limit'], msg: 'too high', input: 101 }] }
  let rejection: AxiosError | undefined
  api.defaults.adapter = async config => {
    rejection = new AxiosError('invalid', 'ERR_BAD_REQUEST', config, undefined, {
      config, data, headers: {}, status: 422, statusText: 'Unprocessable Entity',
    })
    throw rejection
  }
  const caught = await typedOperation(api, 'get', search, { query: { limit: 101 } }).catch((error: unknown) => error)
  expect(caught).toBe(rejection)
  if (!axios.isAxiosError<SearchError>(caught)) throw new Error('Lost Axios error')
  expect(caught.response?.status).toBe(422)
  expect(caught.response?.data?.detail).toEqual(data.detail)
})

it('shares one cookie refresh for concurrent 401s, retrying each original body with fresh credentials', async () => {
  handlers['POST /api/v2/auth/refresh'] = () => ({ data: { access_token: 'renewed' } })
  let attempts = 0
  handlers[`POST ${batch}`] = () => ++attempts <= 2 ? { status: 401 } : { data: { threads: [] } }
  // SAFETY: installNetworkLedger attached a callable Axios transport to this client.
  const adapter = api.defaults.adapter as AxiosAdapter
  const requests: Array<[unknown, unknown, string]> = []
  api.defaults.adapter = config => {
    if (config.url === '/v2/threads:batchGet') {
      requests.push([config.headers.get('Authorization'), config.headers.get('X-CSRF-Token'), config.data])
    }
    return adapter(config)
  }
  await Promise.all([threadsApi.batchGetSummaries([2]), threadsApi.batchGetSummaries([5])])
  expect(ledger.summary()).toEqual({ [`POST ${batch}`]: 4, 'POST /api/v2/auth/refresh': 1 })
  for (const token of ['reader', 'renewed']) {
    expect(requests.filter(([auth]) => auth === `Bearer ${token}`)).toEqual(expect.arrayContaining(
      [2, 5].map(id => [`Bearer ${token}`, 'proof', JSON.stringify({ thread_ids: [id] })]),
    ))
  }
})
