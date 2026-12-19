import { cleanup, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import BugReportModal from '../components/BugReportModal'

const receipt = {
  id: '6874',
  name: 'bugReports/6874',
  issueUrl: 'https://github.com/JoshCLWren/comic-pile/issues/6874',
}

let restoreMediaQuery: () => void
let restoreRect: () => void

function installDesktopMediaQuery() {
  const original = Object.getOwnPropertyDescriptor(window, 'matchMedia')
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      matches: query.includes('min-width: 768px'),
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }),
  })
  return () => {
    if (original) Object.defineProperty(window, 'matchMedia', original)
    else Reflect.deleteProperty(window, 'matchMedia')
  }
}

function installPanelRect() {
  return vi
    .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
    .mockImplementation(function (this: unknown) {
      const element = this instanceof HTMLElement ? this : null
      const isPanel = element?.getAttribute('role') === 'dialog'
      const left = isPanel && element.style.left ? Number.parseFloat(element.style.left) : isPanel ? 240 : 0
      const top = isPanel && element.style.top ? Number.parseFloat(element.style.top) : isPanel ? 80 : 0
      const width = isPanel ? 512 : 32
      const height = isPanel ? 620 : 32
      // SAFETY: the panel position code reads only the box fields set here, never DOMRect methods.
      return {
        x: left,
        y: top,
        left,
        top,
        width,
        height,
        right: left + width,
        bottom: top + height,
        toJSON: () => ({}),
      } as DOMRect
    })
}

beforeEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 768 })
  restoreMediaQuery = installDesktopMediaQuery()
  restoreRect = installPanelRect()
})

afterEach(() => {
  cleanup()
  restoreRect()
  restoreMediaQuery()
  vi.restoreAllMocks()
})

it('keeps the draft, report type and diagnostics through a move, then submits normally', async () => {
  const user = userEvent.setup()
  const onSubmit = vi.fn().mockResolvedValue(receipt)
  render(<BugReportModal isOpen onClose={vi.fn()} onSubmit={onSubmit} diagnosticData={null} />)
  const dialog = screen.getByTestId('bug-report-modal')
  await waitFor(() => expect(dialog).toHaveStyle({ left: '240px', top: '80px' }))

  await user.click(screen.getByRole('radio', { name: 'Feature request' }))
  await user.type(screen.getByLabelText('Title'), 'Movable feedback')
  await user.type(screen.getByLabelText('Description'), 'The panel keeps this draft.')

  const handle = screen.getByRole('button', { name: 'Move feedback panel' })
  fireEvent.pointerDown(handle, { pointerId: 1, button: 0, clientX: 300, clientY: 120 })
  fireEvent.pointerMove(handle, { pointerId: 1, clientX: 600, clientY: 400 })
  fireEvent.pointerUp(handle, { pointerId: 1 })

  expect(dialog).toHaveStyle({ left: '504px', top: '140px' })
  expect(screen.getByLabelText('Title')).toHaveValue('Movable feedback')
  expect(screen.getByLabelText('Description')).toHaveValue('The panel keeps this draft.')
  expect(screen.getByRole('radio', { name: 'Feature request' })).toBeChecked()

  await user.click(screen.getByRole('button', { name: 'Submit Request' }))
  expect(await screen.findByRole('status')).toHaveTextContent('Feature request sent')
  expect(onSubmit).toHaveBeenCalledWith('feature', 'Movable feedback', 'The panel keeps this draft.')
})

it('keeps the draft visible when submission fails', async () => {
  const user = userEvent.setup()
  const onSubmit = vi.fn().mockRejectedValue(new Error('GitHub unavailable'))
  render(<BugReportModal isOpen onClose={vi.fn()} onSubmit={onSubmit} diagnosticData={null} />)
  const dialog = screen.getByTestId('bug-report-modal')
  await waitFor(() => expect(dialog).toHaveStyle({ left: '240px', top: '80px' }))

  await user.type(screen.getByLabelText('Title'), 'Still here')
  await user.type(screen.getByLabelText('Description'), 'After a failed submit.')
  const handle = screen.getByRole('button', { name: 'Move feedback panel' })
  fireEvent.keyDown(handle, { key: 'ArrowRight' })
  await user.click(screen.getByRole('button', { name: 'Submit Report' }))

  expect(await screen.findByText('GitHub unavailable')).toBeInTheDocument()
  expect(screen.getByLabelText('Title')).toHaveValue('Still here')
  expect(screen.getByLabelText('Description')).toHaveValue('After a failed submit.')
  expect(screen.getByTestId('bug-report-modal')).toBeInTheDocument()
})

it('keeps Escape dismissal in the floating presentation', async () => {
  const onClose = vi.fn()
  render(<BugReportModal isOpen onClose={onClose} onSubmit={vi.fn()} diagnosticData={null} />)
  fireEvent.keyDown(document, { key: 'Escape' })
  expect(onClose).toHaveBeenCalledTimes(1)
})

it('keeps the typed draft when the floating backdrop is clicked, and still closes on Escape', async () => {
  const user = userEvent.setup()
  const onClose = vi.fn()
  render(<BugReportModal isOpen onClose={onClose} onSubmit={vi.fn()} diagnosticData={null} />)
  await user.type(screen.getByLabelText('Title'), 'Still here')
  await user.type(screen.getByLabelText('Description'), 'A stray inspection click must not lose this.')
  const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
  if (!(backdrop instanceof HTMLElement)) throw new Error('Backdrop not found')
  expect(backdrop.className).not.toContain('surface-glass')

  await user.click(backdrop)
  expect(onClose).not.toHaveBeenCalled()
  expect(screen.getByLabelText('Title')).toHaveValue('Still here')
  expect(screen.getByLabelText('Description')).toHaveValue('A stray inspection click must not lose this.')

  await user.keyboard('{Escape}')
  expect(onClose).toHaveBeenCalledTimes(1)
})

it('keeps the Bug Report modal semantics intact alongside a non-modal summary panel', () => {
  const onClose = vi.fn()
  render(<BugReportModal isOpen onClose={onClose} onSubmit={vi.fn()} diagnosticData={null} />)
  const dialog = screen.getByTestId('bug-report-modal')
  // BugReportModal opts into Modal's floating presentation, so it remains a
  // dialog with focus trapping, Escape dismissal and root scroll lock.
  expect(dialog).toHaveAttribute('role', 'dialog')
  expect(dialog).toHaveAttribute('aria-modal', 'true')
  expect(screen.getByRole('button', { name: 'Move feedback panel' })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument()
})
