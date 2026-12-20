import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { useState } from 'react'
import { expect, it, vi } from 'vitest'
import Modal from '../components/Modal'

it('renders content and handles close actions', async () => {
  const user = userEvent.setup()
  const handleClose = vi.fn()

  render(
    <Modal isOpen title="Test Modal" onClose={handleClose}>
      <p>Modal content</p>
    </Modal>
  )

  expect(screen.getByText('Modal content')).toBeInTheDocument()
  await user.click(screen.getByRole('button', { name: /close modal/i }))
  const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
  if (!backdrop) {
    throw new Error('Backdrop not found')
  }
  await user.click(backdrop)
  expect(handleClose).toHaveBeenCalled()
})

it('keeps focus on a controlled input while typing across parent rerenders', async () => {
  const user = userEvent.setup()

  function TestModal() {
    const [isOpen, setIsOpen] = useState(true)
    const [title, setTitle] = useState('')

    return (
      <Modal isOpen={isOpen} title="Add Thread" onClose={() => setIsOpen(false)}>
        <label htmlFor="thread-title">Title</label>
        <input
          id="thread-title"
          value={title}
          onChange={event => setTitle(event.target.value)}
        />
      </Modal>
    )
  }

  render(<TestModal />)

  const titleInput = screen.getByLabelText('Title')
  const closeButton = screen.getByRole('button', { name: /close modal/i })

  expect(titleInput).toHaveFocus()
  await user.type(titleInput, 'Saga')

  expect(titleInput).toHaveFocus()
  expect(closeButton).not.toHaveFocus()
  expect(titleInput).toHaveValue('Saga')
})

it('uses an opaque modal surface with a dimmed overlay', () => {
  render(
    <Modal isOpen title="Opaque Modal" onClose={() => {}}>
      <p>Modal content</p>
    </Modal>
  )

  const dialog = screen.getByRole('dialog', { name: 'Opaque Modal' })
  const overlay = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')

  expect(dialog).toHaveClass('surface-modal')
  expect(dialog.className).toContain('surface-modal')
  expect(overlay).not.toBeNull()
  expect(overlay).toHaveClass('surface-glass')

  const stylesheet = readFileSync(resolve(__dirname, '../styles.css'), 'utf8')
  const modalRule = stylesheet.match(/\.surface-modal\s*\{([^}]*)\}/)?.[1] ?? ''
  expect(modalRule).toContain('background: var(--theme-bg-panel);')
  expect(modalRule).toContain('border: 1px solid var(--theme-border);')
  expect(modalRule).not.toContain('rgba(17, 14, 10, 0.95)')
  expect(modalRule).not.toContain('rgba(255, 255, 255, 0.03)')
})

it('returns null while closed and supports fallback focus without autofocus', async () => {
  const onClose = vi.fn()
  const { rerender } = render(
    <Modal isOpen={false} title="Closed" onClose={onClose}>
      <button type="button">Action</button>
    </Modal>,
  )
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument()

  rerender(
    <Modal isOpen title="Open" onClose={onClose} autoFocus={false} data-testid="modal">
      <button type="button">Action</button>
    </Modal>,
  )
  expect(screen.getByRole('button', { name: /close modal/i })).toHaveFocus()

  const user = userEvent.setup()
  await user.keyboard('{Escape}')
  expect(onClose).toHaveBeenCalledTimes(1)
})

it('wraps focus in both tab directions and restores the trigger focus', async () => {
  const trigger = document.createElement('button')
  trigger.textContent = 'Trigger'
  document.body.append(trigger)
  trigger.focus()
  const { unmount } = render(
    <Modal isOpen title="Focus" onClose={() => {}}>
      <input aria-label="First" />
      <button type="button">Last</button>
    </Modal>,
  )
  const close = screen.getByRole('button', { name: /close modal/i })
  const last = screen.getByRole('button', { name: 'Last' })
  close.focus()
  fireEvent.keyDown(document, { key: 'Tab', shiftKey: true })
  expect(last).toHaveFocus()
  last.focus()
  fireEvent.keyDown(document, { key: 'Tab', shiftKey: false })
  expect(close).toHaveFocus()
  unmount()
  expect(trigger).toHaveFocus()
  trigger.remove()
})

it('blocks dismissal and contains focus while close is disabled', () => {
  const onClose = vi.fn()
  const { rerender } = render(
    <Modal isOpen title="Pending" onClose={onClose}>
      <button type="button">Action</button>
    </Modal>,
  )
  screen.getByRole('button', { name: 'Action' }).focus()

  rerender(
    <Modal isOpen title="Pending" onClose={onClose} closeDisabled>
      <button type="button" disabled>Action</button>
    </Modal>,
  )

  const dialog = screen.getByRole('dialog', { name: 'Pending' })
  expect(dialog).toHaveFocus()
  expect(screen.getByRole('button', { name: /close modal/i })).toBeDisabled()
  fireEvent.keyDown(document, { key: 'Escape' })
  const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
  if (!backdrop) throw new Error('Backdrop not found')
  fireEvent.click(backdrop)
  expect(onClose).not.toHaveBeenCalled()

  rerender(
    <Modal isOpen title="Pending" onClose={onClose}>
      <button type="button">Action</button>
    </Modal>,
  )
  expect(dialog).toHaveFocus()
  fireEvent.keyDown(document, { key: 'Tab', shiftKey: true })
  expect(screen.getByRole('button', { name: 'Action' })).toHaveFocus()
})

it('restores focus to an explicit completion target when the trigger is gone', () => {
  const trigger = document.createElement('button')
  const completionTarget = document.createElement('button')
  trigger.textContent = 'Trigger'
  completionTarget.textContent = 'Reading Lists'
  document.body.append(trigger, completionTarget)
  trigger.focus()

  const { unmount } = render(
    <Modal
      isOpen
      title="Deleted"
      onClose={() => {}}
      returnFocusRef={{ current: completionTarget }}
    >
      <button type="button">Action</button>
    </Modal>,
  )
  unmount()

  expect(completionTarget).toHaveFocus()
  trigger.remove()
  completionTarget.remove()
})

it('keeps the root lock until overlapping modals have both closed', () => {
  const root = document.createElement('div')
  root.id = 'root'
  document.body.append(root)
  root.style.overflow = 'auto'
  const first = render(<Modal isOpen title="One" onClose={() => {}}>One</Modal>)
  const second = render(<Modal isOpen title="Two" onClose={() => {}}>Two</Modal>)
  expect(root.style.overflow).toBe('hidden')
  first.rerender(<Modal isOpen={false} title="One" onClose={() => {}}>One</Modal>)
  expect(root.style.overflow).toBe('hidden')
  second.unmount()
  expect(root.style.overflow).toBe('auto')
  root.remove()
})

it('uses the close button as the autofocus fallback', () => {
  render(
    <Modal isOpen title="Empty" onClose={() => {}} autoFocus={false}>
      <p>No controls</p>
    </Modal>,
  )

  expect(screen.getByRole('button', { name: /close modal/i })).toHaveFocus()
})

it('does not wrap focus when tabbing from a middle focusable element', () => {
  // Covers the false arms of the shift/non-shift focus-wrap guards in the keydown handler
  render(
    <Modal isOpen title="Focus Wrap" onClose={() => {}}>
      <input aria-label="First field" />
      <input aria-label="Middle field" />
      <button type="button">Last</button>
    </Modal>,
  )
  const middle = screen.getByLabelText('Middle field')
  middle.focus()
  // shift+tab from a non-first element: activeElement !== firstElement -> no wrap
  fireEvent.keyDown(document, { key: 'Tab', shiftKey: true })
  // tab from a non-last element: activeElement !== lastElement -> no wrap
  fireEvent.keyDown(document, { key: 'Tab', shiftKey: false })
  expect(middle).toHaveFocus()
})

it('Escape dismisses only the topmost overlapping modal', async () => {
  const user = userEvent.setup()
  const firstOnClose = vi.fn()
  const secondOnClose = vi.fn()

  render(
    <Modal isOpen title="One" onClose={firstOnClose}>
      <button type="button">One action</button>
    </Modal>,
  )
  render(
    <Modal isOpen title="Two" onClose={secondOnClose}>
      <button type="button">Two action</button>
    </Modal>,
  )

  await user.keyboard('{Escape}')
  expect(secondOnClose).toHaveBeenCalledTimes(1)
  expect(firstOnClose).not.toHaveBeenCalled()
})

it('backdrop click on the topmost overlapping modal closes only it', async () => {
  const user = userEvent.setup()
  const firstOnClose = vi.fn()
  const secondOnClose = vi.fn()

  render(
    <Modal isOpen title="One" onClose={firstOnClose}>
      <button type="button">One action</button>
    </Modal>,
  )
  render(
    <Modal isOpen title="Two" onClose={secondOnClose}>
      <button type="button">Two action</button>
    </Modal>,
  )

  const backdrops = document.querySelectorAll('[data-overlay-root="true"] [aria-hidden="true"]')
  const topmostBackdrop = backdrops[backdrops.length - 1]
  // SAFETY: the queried node is the element the component rendered under test
  await user.click(topmostBackdrop as HTMLElement)
  expect(secondOnClose).toHaveBeenCalledTimes(1)
  expect(firstOnClose).not.toHaveBeenCalled()
})

it('restores focus to the still-mounted lower modal when the topmost modal closes', async () => {
  const user = userEvent.setup()

  function NestedModals() {
    const [topOpen, setTopOpen] = useState(true)

    return (
      <>
        <Modal isOpen title="One" onClose={() => {}}>
          <input aria-label="Lower field" />
        </Modal>
        <Modal isOpen={topOpen} title="Two" onClose={() => setTopOpen(false)}>
          <input aria-label="Top field" />
        </Modal>
      </>
    )
  }

  render(<NestedModals />)

  expect(screen.getByLabelText('Top field')).toHaveFocus()
  await user.keyboard('{Escape}')

  expect(screen.queryByLabelText('Top field')).not.toBeInTheDocument()
  expect(screen.getByLabelText('Lower field')).toHaveFocus()
})

it('closing the topmost modal lets Escape dismiss the still-mounted modal below it', async () => {
  const user = userEvent.setup()
  const firstOnClose = vi.fn()
  const secondOnClose = vi.fn()

  function NestedModals() {
    const [topOpen, setTopOpen] = useState(true)

    return (
      <>
        <Modal isOpen title="One" onClose={firstOnClose}>
          <button type="button">One action</button>
        </Modal>
        <Modal
          isOpen={topOpen}
          title="Two"
          onClose={() => {
            secondOnClose()
            setTopOpen(false)
          }}
        >
          <button type="button">Two action</button>
        </Modal>
      </>
    )
  }

  render(<NestedModals />)

  await user.keyboard('{Escape}')
  expect(secondOnClose).toHaveBeenCalledTimes(1)
  expect(firstOnClose).not.toHaveBeenCalled()
  expect(screen.queryByRole('dialog', { name: 'Two' })).not.toBeInTheDocument()

  await user.keyboard('{Escape}')
  expect(firstOnClose).toHaveBeenCalledTimes(1)
})

it('raises an earlier DOM modal above a later modal when it reopens', async () => {
  const user = userEvent.setup()
  const firstOnClose = vi.fn()
  const secondOnClose = vi.fn()

  function ReopenHarness() {
    const [firstOpen, setFirstOpen] = useState(false)
    const [secondOpen, setSecondOpen] = useState(true)

    return (
      <>
        <Modal
          isOpen={firstOpen}
          title="One"
          onClose={() => {
            firstOnClose()
            setFirstOpen(false)
          }}
        >
          <button type="button">One action</button>
        </Modal>
        <Modal
          isOpen={secondOpen}
          title="Two"
          onClose={() => {
            secondOnClose()
            setSecondOpen(false)
          }}
        >
          <button type="button" onClick={() => setFirstOpen(true)}>
            Reopen first
          </button>
        </Modal>
      </>
    )
  }

  render(<ReopenHarness />)
  await user.click(screen.getByRole('button', { name: 'Reopen first' }))

  const firstDialog = screen.getByText('One').closest('[role="dialog"]')
  const secondDialog = screen.getByText('Two').closest('[role="dialog"]')
  if (!firstDialog || !secondDialog) {
    throw new Error('Expected both modal dialogs to be mounted')
  }
  const firstLayer = Number(firstDialog.parentElement?.style.zIndex)
  const secondLayer = Number(secondDialog.parentElement?.style.zIndex)

  expect(firstLayer).toBeGreaterThan(secondLayer)

  await user.keyboard('{Escape}')
  expect(firstOnClose).toHaveBeenCalledTimes(1)
  expect(secondOnClose).not.toHaveBeenCalled()
  expect(screen.queryByRole('dialog', { name: 'One' })).not.toBeInTheDocument()
  expect(screen.getByText('Two').closest('[role="dialog"]')).toBeInTheDocument()

  const secondBackdrop = secondDialog.parentElement?.querySelector('[aria-hidden="true"]')
  if (!secondBackdrop) {
    throw new Error('Second modal backdrop not found')
  }
  await user.click(secondBackdrop)
  expect(secondOnClose).toHaveBeenCalledTimes(1)
})
