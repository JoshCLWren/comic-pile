import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import api from '../services/api'
import {
  COMICVINE_RELATED_TIMEOUT_MS,
  COMICVINE_ROSTER_TIMEOUT_MS,
  SERIES_IMPORT_TIMEOUT_MS,
  comicVineApi,
} from '../services/api-comicvine'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

/** One request the service sent, as the ledger saw it plus the client budget and body. */
interface SentRequest {
  route: string
  query: Record<string, string[]>
  timeout: number | undefined
  body: string | undefined
}

const CSRF = 'GET /api/v2/auth/csrf'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let answer: object | null
let budgets: Array<{ timeout: number | undefined; body: string | undefined }>

/** Requests the service sent, in order, without the client's CSRF prefetch. */
const sent = (): SentRequest[] =>
  ledger
    .requests()
    .map((request, index) => ({
      route: `${request.method} ${request.path}`,
      query: request.query,
      timeout: budgets[index].timeout,
      body: budgets[index].body,
    }))
    .filter(request => request.route !== CSRF)

beforeEach(() => {
  answer = {}
  budgets = []
  ledger = installNetworkLedger(api, { defaultResponse: { status: 200, data: {} } })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    budgets.push({ timeout: config.timeout, body: config.data ? String(config.data) : undefined })
    return ledgerAdapter(config).then(response =>
      response.config.url?.endsWith('/auth/csrf') ? response : { ...response, data: answer },
    )
  }
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('comicVineApi metadata corrections (#6761)', () => {
  it('lists corrections for the requested issue without a request body', async () => {
    answer = { issue_id: 42, corrections: [] }

    await expect(comicVineApi.listCorrections(42)).resolves.toEqual(answer)
    expect(sent()).toMatchObject([
      { route: 'GET /api/v2/comicvine/issues/42/metadata:corrections', query: {}, body: undefined },
    ])
  })

  it('sends correction and revert bodies without inventing an optional reason', async () => {
    answer = { issue_id: 42, corrections: [] }

    await expect(comicVineApi.applyCorrection(42, 'title', 'Corrected title')).resolves.toEqual(answer)
    await expect(comicVineApi.revertCorrection(42, 17)).resolves.toEqual(answer)
    expect(sent()).toMatchObject([
      {
        route: 'POST /api/v2/comicvine/issues/42/metadata:correct',
        query: {},
        body: JSON.stringify({ field_name: 'title', canonical_value: 'Corrected title' }),
      },
      {
        route: 'POST /api/v2/comicvine/issues/42/metadata:revert',
        query: {},
        body: JSON.stringify({ correction_id: 17 }),
      },
    ])
  })
})

describe('comicVineApi issue identity operations (#6761)', () => {
  it('reads, confirms, replaces, refreshes and removes one issue identity by path', async () => {
    answer = { issue_id: 42 }

    await comicVineApi.getIssueIdentity(42)
    await comicVineApi.confirmIdentity(42, 9001)
    await comicVineApi.replaceIdentity(42, 9002)
    await comicVineApi.refreshMetadata(42)
    await comicVineApi.removeIdentity(42)

    expect(sent()).toMatchObject([
      { route: 'GET /api/v2/comicvine/issues/42/identity', query: {}, body: undefined },
      {
        route: 'POST /api/v2/comicvine/issues/42/identity:confirm',
        query: {},
        body: JSON.stringify({ comicvine_issue_id: 9001 }),
      },
      {
        route: 'POST /api/v2/comicvine/issues/42/identity:replace',
        query: {},
        body: JSON.stringify({ comicvine_issue_id: 9002 }),
      },
      { route: 'POST /api/v2/comicvine/issues/42/metadata:refresh', query: {}, body: undefined },
      { route: 'DELETE /api/v2/comicvine/issues/42/identity', query: {}, body: undefined },
    ])
  })

  it('imports one issue with the contract request body', async () => {
    answer = { thread_id: 7, issue_id: 8, external_identity_id: 9 }

    await comicVineApi.importIssue({
      title: 'Saga',
      comicvine_issue_id: 4000,
      issue_number: '1',
    })

    expect(sent()).toMatchObject([
      {
        route: 'POST /api/v2/comicvine/issues:import',
        query: {},
        body: JSON.stringify({ title: 'Saga', comicvine_issue_id: 4000, issue_number: '1' }),
      },
    ])
  })
})

describe('comicVineApi series import (#3445)', () => {
  it('gives the series import its own request budget instead of the shared default', async () => {
    answer = { thread_id: 501 }

    await comicVineApi.importSeries({ comicvine_volume_id: 42, already_read_count: 0 })

    expect(sent()).toEqual([
      {
        route: 'POST /api/v2/comicvine/series:import',
        query: {},
        timeout: SERIES_IMPORT_TIMEOUT_MS,
        body: JSON.stringify({ comicvine_volume_id: 42, already_read_count: 0 }),
      },
    ])
    // A series import adopts every provider issue for one volume, so the shared
    // 10s default expired while the server kept importing and committed anyway,
    // which the client reported as "Network error" on a successful import.
    expect(SERIES_IMPORT_TIMEOUT_MS).toBeGreaterThan(10_000)
  })

  it('reads one volume committed import status from the server', async () => {
    answer = {
      comicvine_volume_id: 42,
      imported: true,
      thread_id: 501,
      series_name: 'Stormwatch',
      issue_count: 12,
    }

    const status = await comicVineApi.getSeriesImportStatus(42)

    expect(sent().map(request => request.route)).toEqual([
      'GET /api/v2/comicvine/series/42/import-status',
    ])
    expect(status.imported).toBe(true)
    expect(status.thread_id).toBe(501)
    expect(status.issue_count).toBe(12)
  })
})

describe('comicVineApi native v2 provider reads (#4835)', () => {
  it('searches series on the v2 route with the shared default budget', async () => {
    await comicVineApi.searchSeries('Saga', 10, 20)

    expect(sent()).toEqual([
      {
        route: 'GET /api/v2/comicvine/search/series',
        query: { q: ['Saga'], limit: ['10'], offset: ['20'] },
        timeout: api.defaults.timeout,
        body: undefined,
      },
    ])
  })

  it('adds the owned issue context only when ranking candidates (#6348)', async () => {
    await comicVineApi.searchSeries('Saga', 10, 0, 43)

    expect(sent().map(request => request.query)).toEqual([
      { q: ['Saga'], limit: ['10'], offset: ['0'], issue_id: ['43'] },
    ])
  })

  it('gives the roster-backed resolve and series-issues reads a budget above the 50s server deadline', async () => {
    await comicVineApi.resolveIdentity('https://comicvine.gamespot.com/saga/4050-9/')
    await comicVineApi.getSeriesIssues(9, 'Saga')

    expect(sent()).toEqual([
      {
        route: 'GET /api/v2/comicvine/resolve',
        query: { input: ['https://comicvine.gamespot.com/saga/4050-9/'] },
        timeout: COMICVINE_ROSTER_TIMEOUT_MS,
        body: undefined,
      },
      {
        route: 'GET /api/v2/comicvine/series/9/issues',
        query: { series_name: ['Saga'] },
        timeout: COMICVINE_ROSTER_TIMEOUT_MS,
        body: undefined,
      },
    ])
    expect(COMICVINE_ROSTER_TIMEOUT_MS).toBeGreaterThan(50_000)
  })
})

describe('comicVineApi related discovery (#6194)', () => {
  it('gives the related-issue projection its own budget above the shared 10s default', async () => {
    answer = null

    await comicVineApi.getIssueIntelligence(42, true)

    expect(sent()).toEqual([
      {
        route: 'GET /api/v2/issues/42/comicvine',
        query: { include_related: ['true'] },
        timeout: COMICVINE_RELATED_TIMEOUT_MS,
        body: undefined,
      },
    ])
    expect(COMICVINE_RELATED_TIMEOUT_MS).toBeGreaterThan(10_000)
  })

  it('keeps the ordinary intelligence read on the shared default budget', async () => {
    answer = null

    await comicVineApi.getIssueIntelligence(42)

    expect(sent()).toEqual([
      {
        route: 'GET /api/v2/issues/42/comicvine',
        query: {},
        timeout: api.defaults.timeout,
        body: undefined,
      },
    ])
  })
})
