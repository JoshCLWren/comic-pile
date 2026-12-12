import { describe, expect, test } from 'vitest'
import { renderAppAtRoute } from './appNetworkHarness'

const healthyHandlers = {
  'GET /api/v2/roll/die-state': () => ({ data: { die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 20, last_roll: null } }),
  'GET /api/v2/roll/eligible-issue-ids': () => ({ data: { die: 20, issue_ids: [401], thread_ids: [44], pool_reason: 'ready', graph_status: 'ok' } }),
  'GET /api/v2/roll/tagFilters': () => ({ data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' } }),
  'GET /api/v2/issues/cards': () => ({ data: { items: [] } }),
}

describe('debug roll home rows', () => {
  test('rows at / authenticated', async () => {
    const app = renderAppAtRoute('/', { auth: 'authenticated', handlers: healthyHandlers })
    await app.settle()
    console.log('ROWS:', JSON.stringify(app.rows(), null, 1))
    console.log('UNHANDLED:', JSON.stringify(app.ledger.unhandled()))
    expect(true).toBe(true)
  })
})
