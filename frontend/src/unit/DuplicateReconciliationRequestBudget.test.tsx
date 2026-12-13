import { render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import DuplicateReconciliationPage from '../pages/DuplicateReconciliationPage'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger

describe('/duplicate-reconciliation request budget', () => {
  beforeEach(() => {
    ledger = installNetworkLedger(api, {
      handlers: { 'GET /api/v2/issue-duplicate-reconciliation/detect': () => ({ data: { groups: [] } }) },
    })
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('renders the route with exactly one detection request and no write requests', async () => {
    render(<DuplicateReconciliationPage />)

    expect(await screen.findByText('No duplicate groups detected.')).toBeInTheDocument()
    await waitFor(() => expect(ledger.requests()).toHaveLength(1))
    expect(ledger.requests().map(request => `${request.method} ${request.path}`)).toEqual([
      'GET /api/v2/issue-duplicate-reconciliation/detect',
    ])
  })
})
