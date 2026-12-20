import { render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { expect, it, vi } from 'vitest'
import BugReportModal from '../components/BugReportModal'

const receipt = {
  id: '6331',
  name: 'bugReports/6331',
  issueUrl: 'https://github.com/JoshCLWren/comic-pile/issues/6331',
}

it('confirms the created issue number and link after a successful submit', async () => {
  const user = userEvent.setup()
  const onSubmit = vi.fn().mockResolvedValue(receipt)
  const onClose = vi.fn()

  render(<BugReportModal isOpen onClose={onClose} onSubmit={onSubmit} diagnosticData={null} />)

  await user.type(screen.getByLabelText('Title'), 'A title')
  await user.type(screen.getByLabelText('Description'), 'A description')
  await user.click(screen.getByRole('button', { name: /submit report/i }))

  const status = await screen.findByRole('status')
  expect(status).toHaveTextContent('Bug report sent')
  expect(status).toHaveTextContent('#6331')
  expect(screen.getByRole('link', { name: 'View issue #6331 on GitHub' })).toHaveAttribute(
    'href',
    receipt.issueUrl,
  )
  expect(onClose).not.toHaveBeenCalled()

  await user.click(screen.getByRole('button', { name: 'Done' }))
  expect(onClose).toHaveBeenCalledOnce()
})

it('uses feature-request wording for a feature receipt', async () => {
  const user = userEvent.setup()
  const onSubmit = vi.fn().mockResolvedValue(receipt)

  render(<BugReportModal isOpen onClose={vi.fn()} onSubmit={onSubmit} diagnosticData={null} />)

  await user.click(screen.getByLabelText('Feature request'))
  await user.type(screen.getByLabelText('Title'), 'A feature')
  await user.type(screen.getByLabelText('Description'), 'A description')
  await user.click(screen.getByRole('button', { name: /submit request/i }))

  expect(await screen.findByRole('status')).toHaveTextContent('Feature request sent')
})

it('reopens with an empty form after the receipt is dismissed', async () => {
  const user = userEvent.setup()
  const onSubmit = vi.fn().mockResolvedValue(receipt)
  const onClose = vi.fn()
  const { rerender } = render(
    <BugReportModal isOpen onClose={onClose} onSubmit={onSubmit} diagnosticData={null} />,
  )

  await user.type(screen.getByLabelText('Title'), 'A title')
  await user.type(screen.getByLabelText('Description'), 'A description')
  await user.click(screen.getByRole('button', { name: /submit report/i }))
  await screen.findByRole('status')

  rerender(<BugReportModal isOpen={false} onClose={onClose} onSubmit={onSubmit} diagnosticData={null} />)
  rerender(<BugReportModal isOpen onClose={onClose} onSubmit={onSubmit} diagnosticData={null} />)

  expect(screen.queryByTestId('bug-report-success')).not.toBeInTheDocument()
  expect(screen.getByLabelText('Title')).toHaveValue('')
  expect(screen.getByLabelText('Description')).toHaveValue('')
})
