import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { MarqueeTitle } from '../components/MarqueeTitle'
import IssueCorrectionDialog from '../components/IssueCorrectionDialog'
import MigrationDialog from '../components/MigrationDialog'

import api from '../services/api'
import {
  installNetworkLedger,
  type HandlerMap,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let handlers: HandlerMap

/** Serve the v2 issue routes a migration of `total` unread issues composes. */
function serveMigration(threadId: number, total: number, title: string) {
  handlers[`POST /api/v2/threads/${threadId}/issues`] = () => ({ data: { issues: [], next_page_token: null } })
  handlers[`GET /api/v2/threads/${threadId}/issues`] = () => ({
    data: {
      issues: Array.from({ length: total }, (_, index) => ({
        id: threadId * 100 + index + 1,
        issue_number: String(index + 1),
        status: 'unread',
      })),
      next_page_token: null,
    },
  })
  handlers['POST /api/v2/issue-read-markers'] = () => ({ data: {} })
  handlers[`GET /api/v2/threads/${threadId}`] = () => ({ data: { id: threadId, title } })
}

/** Requests the dialogs sent, as `METHOD path`, without the client's CSRF prefetch. */
const routes = () =>
  ledger
    .requests()
    .map(request => `${request.method} ${request.path}`)
    .filter(route => route !== 'GET /api/v2/auth/csrf')

describe('edge component behavior', () => {
  beforeEach(() => {
    handlers = {}
    ledger = installNetworkLedger(api, { handlers })
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })
  it('renders wrapped title without overflow clipping', () => {
    const { container } = render(<MarqueeTitle title="A title" className="extra" />)
    expect(container).toHaveTextContent('A title')
    // SAFETY: the queried node is the element the component rendered under test
    const heading = container.querySelector('h3') as HTMLElement
    expect(heading).toHaveClass('whitespace-normal', 'break-words', 'extra')
  })

  it('renders a compact title wrapped properly', () => {
    const { container } = render(<MarqueeTitle title="Fits" />)
    // SAFETY: the queried node is the element the component rendered under test
    const heading = container.querySelector('h3') as HTMLElement
    expect(heading).toHaveTextContent('Fits')
    expect(heading).toHaveClass('whitespace-normal', 'break-words')
    expect(heading.querySelector('[aria-hidden="true"]')).not.toBeInTheDocument()
  })

  it('corrects existing and newly inserted issue numbers', async () => {
    handlers['GET /api/v2/threads/1/issues'] = () => ({ data: { issues: [
      { id: 1, thread_id: 1, issue_number: '1', status: 'read', read_at: 'now', created_at: 'now' },
      { id: 2, thread_id: 1, issue_number: '2', status: 'unread', read_at: null, created_at: 'now' },
    ], next_page_token: null } })
    handlers['GET /api/v2/threads/1/issueDependencies'] = () => ({ data: { issues: [] } })
    handlers['DELETE /api/v2/issues/1/read-markers'] = () => ({ data: {} })
    const onClose = vi.fn(); const onSuccess = vi.fn(); const user = userEvent.setup()
    render(<IssueCorrectionDialog isOpen threadId={1} currentIssueNumber="2" totalIssues={2} threadTitle="Saga" onClose={onClose} onSuccess={onSuccess} />)
    await waitFor(() => expect(screen.getByLabelText('Increase issue number')).toBeInTheDocument())
    await user.click(screen.getByRole('button', { name: 'Decrease issue number' }))
    await user.click(screen.getByRole('button', { name: 'Review changes' }))
    await screen.findByTestId('bulk-read-preview')
    await user.click(screen.getByRole('button', { name: 'Confirm bulk read' }))
    await waitFor(() => expect(onSuccess).toHaveBeenCalled())
    expect(routes()).toContain('GET /api/v2/threads/1/issues')
    expect(routes()).toContain('GET /api/v2/threads/1/issueDependencies')
    expect(routes()).toContain('DELETE /api/v2/issues/1/read-markers')
    expect(ledger.unhandled().filter(route => route !== 'GET /api/v2/auth/csrf')).toEqual([])
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onClose).toHaveBeenCalled()
  })

  it('shows migration warnings for near-complete and completed series', async () => {
    const user = userEvent.setup()
    serveMigration(1, 10, 'Saga')
    const onComplete = vi.fn()
    render(<MigrationDialog thread={{ id: 1, title: 'Saga' }} onComplete={onComplete} onSkip={vi.fn()} onClose={vi.fn()} />)
    await user.type(screen.getByLabelText(/Last Issue Read/), '9')
    await user.type(screen.getByLabelText(/Total Issues/), '10')
    expect(screen.getByRole('status')).toHaveTextContent(/Almost done|One issue away/)
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    await waitFor(() => expect(onComplete).toHaveBeenCalledWith({ id: 1, title: 'Saga' }))
    expect(routes()).toEqual([
      'POST /api/v2/threads/1/issues',
      'GET /api/v2/threads/1/issues',
      'POST /api/v2/issue-read-markers',
      'GET /api/v2/threads/1',
    ])
  })

  it('validates migration input, previews boundaries, and confirms skipping', async () => {
    const user = userEvent.setup()
    const onSkip = vi.fn()
    const onClose = vi.fn()
    handlers['POST /api/v2/threads/2/issues'] = () => ({ status: 503, data: { detail: 'migration failed' } })
    render(<MigrationDialog thread={{ id: 2, title: 'Other' }} onComplete={vi.fn()} onSkip={onSkip} onClose={onClose} />)
    await user.click(screen.getByRole('button', { name: 'Start Tracking' }))
    expect(screen.getByRole('alert')).toHaveTextContent('fill in both')
    await user.type(screen.getByLabelText(/Last Issue Read/), '0')
    await user.type(screen.getByLabelText(/Total Issues/), '5')
    expect(screen.getByText(/all 5 issues will be marked as unread/i)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Start Tracking' }))
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('migration failed'))
    expect(routes()).toEqual(['POST /api/v2/threads/2/issues'])
    await user.click(screen.getByRole('button', { name: 'Skip' }))
    await user.click(screen.getByRole('button', { name: 'Yes, Skip' }))
    expect(onSkip).toHaveBeenCalled()
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onClose).toHaveBeenCalled()
  })

  it('covers completion warnings and migration boundary validation', async () => {
    const user = userEvent.setup()
    serveMigration(3, 10, 'Complete')
    const onComplete = vi.fn()
    const { unmount } = render(<MigrationDialog thread={{ id: 3, title: 'Complete' }} onComplete={onComplete} onSkip={vi.fn()} onClose={vi.fn()} />)
    await user.type(screen.getByLabelText(/Last Issue Read/), '10')
    await user.type(screen.getByLabelText(/Total Issues/), '10')
    expect(screen.getByRole('status')).toHaveTextContent(/Completing the series/)
    expect(screen.getByText(/All 10 issues will be marked as read/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Start Tracking' }))
    await waitFor(() => expect(onComplete).toHaveBeenCalledWith({ id: 3, title: 'Complete' }))
    unmount()

    const onClose = vi.fn()
    render(<MigrationDialog thread={{ id: 4, title: 'Invalid' }} onComplete={vi.fn()} onSkip={vi.fn()} onClose={onClose} />)
    await user.type(screen.getByLabelText(/Last Issue Read/), '-1')
    await user.type(screen.getByLabelText(/Total Issues/), '0')
    fireEvent.submit(screen.getByRole('button', { name: 'Start Tracking' }).closest('form')!)
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent(/negative|greater than 0/))
    const dialog = screen.getByRole('dialog')
    // SAFETY: the queried node is the element the component rendered under test
    const backdrop = dialog.previousElementSibling as HTMLElement
    fireEvent.click(backdrop)
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})
