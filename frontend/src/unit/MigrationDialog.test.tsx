import { cleanup, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import type { AxiosAdapter } from 'axios'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import MigrationDialog from '../components/MigrationDialog'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const thread = { id: 7, title: 'Saga' }
const CREATE = 'POST /api/v2/threads/7/issues'
const LIST = 'GET /api/v2/threads/7/issues'
const MARK_READ = 'POST /api/v2/issue-read-markers'
const THREAD = 'GET /api/v2/threads/7'
const CSRF = 'GET /api/v2/auth/csrf'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let createAnswers: LedgerResponse[]
let bodies: string[]

/** Requests the dialog sent, as `METHOD path`, without the client's CSRF prefetch. */
const routes = () =>
  ledger.requests().map(request => `${request.method} ${request.path}`).filter(route => route !== CSRF)

describe('MigrationDialog', () => {
  beforeEach(() => {
    createAnswers = []
    bodies = []
    ledger = installNetworkLedger(api, {
      handlers: {
        [CREATE]: () => createAnswers.shift() ?? { data: { issues: [], next_page_token: null } },
        [LIST]: () => ({
          data: {
            issues: [1, 2, 3, 4, 5].map(n => ({ id: 70 + n, issue_number: String(n), status: 'unread' })),
            next_page_token: null,
          },
        }),
        [MARK_READ]: () => ({ data: {} }),
        [THREAD]: () => ({ data: { id: 7, title: 'Saga' } }),
      },
    })
    // SAFETY: the ledger installs an axios adapter on the client it is given.
    const ledgerAdapter = api.defaults.adapter as AxiosAdapter
    api.defaults.adapter = config => {
      if (config.data) bodies.push(String(config.data))
      return ledgerAdapter(config)
    }
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('validates migration values and previews boundary states', async () => {
    const user = userEvent.setup()
    render(<MigrationDialog thread={thread} onComplete={vi.fn()} onSkip={vi.fn()} onClose={vi.fn()} />)
    const last = screen.getByLabelText(/Last Issue Read/)
    const total = screen.getByLabelText(/Total Issues/)
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    expect(screen.getByRole('alert')).toHaveTextContent('Please fill in both fields')
    await user.type(last, '0'); await user.type(total, '5')
    expect(screen.getByRole('status')).toHaveTextContent('Starting fresh')
    expect(screen.getByText(/All 5 issues will be marked as unread/)).toBeInTheDocument()
    await user.clear(last); await user.type(last, '4')
    expect(screen.getByRole('status')).toHaveTextContent('One issue away')
    await user.clear(last); await user.type(last, '5')
    expect(screen.getByRole('status')).toHaveTextContent('Completing the series')
    expect(screen.getByText(/All 5 issues will be marked as read/)).toBeInTheDocument()
    expect(screen.getByRole('dialog').textContent ?? '').not.toMatch(
      /[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u,
    )
    fireEvent.change(last, { target: { value: '1' } })
    fireEvent.change(total, { target: { value: '0' } })
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    expect(screen.getByRole('alert')).toHaveTextContent('Total issues must be greater than 0')
    await user.clear(total); await user.type(total, '5'); await user.clear(last); await user.type(last, '6')
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    expect(screen.getByRole('alert')).toHaveTextContent('cannot exceed')
    expect(routes()).toEqual([])
  })

  it('submits successfully and exposes API failures and skip confirmation', async () => {
    const user = userEvent.setup(); const onComplete = vi.fn(); const onSkip = vi.fn(); const onClose = vi.fn()
    render(<MigrationDialog thread={thread} onComplete={onComplete} onSkip={onSkip} onClose={onClose} />)
    await user.type(screen.getByLabelText(/Last Issue Read/), '2')
    await user.type(screen.getByLabelText(/Total Issues/), '5')
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    await waitFor(() => expect(onComplete).toHaveBeenCalledWith({ id: 7, title: 'Saga' }))
    // The migration creates the issues, re-reads them, marks the first two read, then reloads the series.
    expect(routes()).toEqual([CREATE, LIST, MARK_READ, THREAD])
    expect(bodies.map(body => JSON.parse(body))).toEqual([
      { issue_range: '1-5' },
      { issue_ids: [71, 72] },
    ])

    cleanup()
    render(<MigrationDialog thread={thread} onComplete={vi.fn()} onSkip={onSkip} onClose={onClose} />)
    await user.click(screen.getByRole('button', { name: 'Skip' }))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await user.click(screen.getByRole('button', { name: 'Skip' }))
    await user.click(screen.getByRole('button', { name: 'Yes, Skip' }))
    expect(onSkip).toHaveBeenCalled()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onClose).toHaveBeenCalled()
  })

  it('keeps the form usable after a migration request fails', async () => {
    const user = userEvent.setup()
    createAnswers = [{ status: 503, data: { detail: 'migration unavailable' } }]
    render(<MigrationDialog thread={thread} onComplete={vi.fn()} onSkip={vi.fn()} onClose={vi.fn()} />)
    await user.type(screen.getByLabelText(/Last Issue Read/), '1')
    await user.type(screen.getByLabelText(/Total Issues/), '3')
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('migration unavailable'))
    expect(screen.getByRole('button', { name: 'Start Tracking' })).toBeEnabled()
    expect(routes()).toEqual([CREATE])
  })

  it('reports numeric validation errors and Axios response messages', async () => {
    const user = userEvent.setup()
    render(<MigrationDialog thread={thread} onComplete={vi.fn()} onSkip={vi.fn()} onClose={vi.fn()} />)
    const last = screen.getByLabelText(/Last Issue Read/)
    const total = screen.getByLabelText(/Total Issues/)
    await user.type(last, '-1')
    await user.type(total, '2')
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    expect(screen.getByRole('alert')).toHaveTextContent('cannot be negative')
    await user.clear(last); await user.type(last, 'abc')
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    expect(screen.getByRole('alert')).toHaveTextContent('Please fill in both fields')
    await user.clear(last); await user.type(last, '1')
    createAnswers = [{ status: 400, data: { message: 'message detail' } }]
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('message detail'))
  })

  it('closes on a backdrop click and cancels an Escape skip confirmation', async () => {
    const onClose = vi.fn()
    render(<MigrationDialog thread={thread} onComplete={vi.fn()} onSkip={vi.fn()} onClose={onClose} />)
    const dialog = screen.getByRole('dialog')
    // SAFETY: the queried node is the element the component rendered under test
    const backdrop = dialog.previousElementSibling as HTMLElement
    fireEvent.click(backdrop)
    expect(onClose).toHaveBeenCalledTimes(1)
    await userEvent.setup().click(screen.getByRole('button', { name: 'Skip' }))
    expect(screen.getByRole('group', { name: 'Confirm skip' })).toBeInTheDocument()
    expect(document.querySelector('.migration-dialog__confirm-overlay')).toBeNull()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(screen.queryByText(/Skip migration/)).not.toBeInTheDocument()
    expect(onClose).toHaveBeenCalledTimes(1)
  })

})
