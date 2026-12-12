import { describe, expect, test } from 'vitest'
import { renderAppAtRoute } from './appNetworkHarness'

describe('debug roll home rows', () => {
  test('rows at / authenticated', async () => {
    const app = renderAppAtRoute('/', { auth: 'authenticated' })
    await app.settle()
    console.log('ROWS:', JSON.stringify(app.rows(), null, 1))
    console.log('UNHANDLED:', JSON.stringify(app.ledger.unhandled()))
    expect(true).toBe(true)
  })
})
