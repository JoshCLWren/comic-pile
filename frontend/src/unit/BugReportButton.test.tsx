import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import type { ReactElement } from 'react'
import { beforeEach, expect, it, vi } from 'vitest'
import BugReportButton from '../components/BugReportButton'
import {
  BugReportRestoreContext,
  type BugReportRestoreContextValue,
} from '../contexts/BugReportRestoreContextValue'

const restoreLastView = vi.fn()

/** Render inside a restore context whose last-view action the test can observe. */
function renderWithRestore(ui: ReactElement) {
  const value: BugReportRestoreContextValue = {
    setRestoreAction: vi.fn(),
    clearRestoreAction: vi.fn(),
    restoreLastView,
  }
  return render(<BugReportRestoreContext.Provider value={value}>{ui}</BugReportRestoreContext.Provider>)
}

beforeEach(() => {
  restoreLastView.mockReset()
})

it('collects diagnostics, submits them, and restores the view when the receipt closes', async () => {
  const user = userEvent.setup()
  const receipt = {
    id: '6334',
    name: 'bugReports/6334',
    issueUrl: 'https://github.com/test/issues/6334',
  }
  const onSubmit = vi.fn().mockResolvedValue(receipt)
  renderWithRestore(<BugReportButton onSubmit={onSubmit} />)

  await user.click(screen.getByRole('button', { name: 'Send feedback' }))
  await user.click(screen.getByRole('radio', { name: 'Feature request' }))
  await user.type(screen.getByLabelText('Title'), 'Title')
  await user.type(screen.getByLabelText('Description'), 'Description')
  await user.click(screen.getByRole('button', { name: 'Submit Request' }))

  // The diagnostics are collected when the report opens, so they describe the page the reader was on.
  expect(onSubmit).toHaveBeenCalledWith(
    'feature',
    'Title',
    'Description',
    expect.objectContaining({ url: window.location.href, errors: expect.any(Array) }),
  )
  expect(await screen.findByText('Feature request sent')).toBeInTheDocument()
  expect(restoreLastView).not.toHaveBeenCalled()

  await user.click(screen.getByRole('button', { name: 'Done' }))
  expect(restoreLastView).toHaveBeenCalledOnce()
})

it('renders the navigation variant and closes without submitting', async () => {
  const user = userEvent.setup()
  const onSubmit = vi.fn()
  renderWithRestore(<BugReportButton onSubmit={onSubmit} variant="nav" />)

  const feedbackButton = screen.getByRole('button', { name: 'Send feedback' })
  expect(feedbackButton.className).toContain('action-quiet')
  expect(feedbackButton.className).not.toContain('nav-item')
  expect(feedbackButton.querySelector('svg')?.getAttribute('class')).toContain('h-6')
  expect(screen.getByText('Feedback')).toBeInTheDocument()
  await user.click(feedbackButton)
  await user.click(screen.getByRole('button', { name: 'Cancel' }))
  expect(screen.queryByRole('button', { name: 'Submit Report' })).not.toBeInTheDocument()
  expect(onSubmit).not.toHaveBeenCalled()
  expect(restoreLastView).not.toHaveBeenCalled()
})
