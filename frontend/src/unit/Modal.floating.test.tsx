import { cleanup, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import Modal from '../components/Modal'
import { clampFloatingPosition } from '../components/useFloatingPanelPosition'

const PANEL_WIDTH = 480
const PANEL_HEIGHT = 640

let restoreMediaQuery: () => void
let restoreRect: () => void

/** The floating presentation is desktop-only, so the matchMedia contract must match md+. */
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

/** jsdom has no layout engine; the dialog reports its inline position and a stable size. */
function installPanelRect() {
  return vi
    .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
    .mockImplementation(function (this: unknown) {
      const element = this instanceof HTMLElement ? this : null
      const isPanel = element?.getAttribute('role') === 'dialog'
      const left = isPanel && element.style.left ? Number.parseFloat(element.style.left) : isPanel ? 300 : 0
      const top = isPanel && element.style.top ? Number.parseFloat(element.style.top) : isPanel ? 100 : 0
      const width = isPanel ? PANEL_WIDTH : 32
      const height = isPanel ? PANEL_HEIGHT : 32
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

function renderFloating(onClose = vi.fn()) {
  render(
    <Modal isOpen title="Floating feedback" presentation="floating" onClose={onClose}>
      <form>
        <label htmlFor="draft-title">Title</label>
        <input id="draft-title" defaultValue="Draft title" />
      </form>
    </Modal>,
  )
  return { dialog: screen.getByRole('dialog', { name: 'Floating feedback' }), onClose }
}

it('opts into a translucent floating surface while ordinary dialogs stay opaque', () => {
  renderFloating()
  const dialog = screen.getByRole('dialog', { name: 'Floating feedback' })
  const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
  expect(dialog).toHaveClass('surface-floating')
  expect(dialog).not.toHaveClass('surface-modal')
  expect(backdrop).not.toHaveClass('surface-glass')
  expect(backdrop?.className).toContain('bg-[var(--theme-bg-page)]/20')

  const stylesheet = readFileSync(resolve(__dirname, '../styles.css'), 'utf8')
  const surfaceRule = stylesheet.match(/\.surface-floating\s*\{([^}]*)\}/)?.[1] ?? ''
  expect(surfaceRule).toContain('color-mix(in srgb, var(--theme-bg-panel) 92%, transparent)')
  expect(surfaceRule).toContain('backdrop-filter: blur(14px)')

  render(
    <Modal isOpen title="Ordinary dialog" onClose={vi.fn()}>
      <p>Ordinary content</p>
    </Modal>,
  )
  const ordinary = screen.getByRole('dialog', { name: 'Ordinary dialog' })
  expect(ordinary).toHaveClass('surface-modal')
  expect(ordinary).not.toHaveClass('surface-floating')
  expect(screen.queryAllByRole('button', { name: 'Move feedback panel' })).toHaveLength(1)
})

it('drags the panel inside the viewport without closing it or losing the draft', async () => {
  const { dialog, onClose } = renderFloating()
  await waitFor(() => expect(dialog).toHaveStyle({ left: '300px', top: '100px' }))
  const handle = screen.getByRole('button', { name: 'Move feedback panel' })

  fireEvent.pointerDown(handle, { pointerId: 1, button: 0, clientX: 400, clientY: 150 })
  fireEvent.pointerMove(handle, { pointerId: 1, clientX: 500, clientY: 250 })
  fireEvent.pointerUp(handle, { pointerId: 1 })

  // 200px down would end at 200px, but the 640px panel must stay above the 768px viewport edge.
  expect(dialog).toHaveStyle({ left: '400px', top: '120px' })
  expect(screen.getByLabelText('Title')).toHaveValue('Draft title')
  expect(onClose).not.toHaveBeenCalled()
})

it('repositions with the keyboard, clamps after resize, and resets with Home', async () => {
  const { dialog } = renderFloating()
  await waitFor(() => expect(dialog).toHaveStyle({ left: '300px', top: '100px' }))
  const handle = screen.getByRole('button', { name: 'Move feedback panel' })
  handle.focus()

  fireEvent.keyDown(handle, { key: 'ArrowLeft' })
  expect(dialog).toHaveStyle({ left: '288px', top: '100px' })

  fireEvent.keyDown(handle, { key: 'ArrowDown', shiftKey: true })
  // The 40px step would reach 140px, but the panel bottom is clamped to the viewport.
  expect(dialog).toHaveStyle({ left: '288px', top: '120px' })

  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 600 })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 400 })
  fireEvent(window, new Event('resize'))
  await waitFor(() => expect(dialog).toHaveStyle({ left: '112px', top: '8px' }))

  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 768 })
  fireEvent.keyDown(handle, { key: 'Home' })
  await waitFor(() => expect(dialog).toHaveStyle({ left: '300px', top: '100px' }))
})

it('keeps a floating panel open when its backdrop is clicked, and still closes on Escape', async () => {
  const { dialog, onClose } = renderFloating()
  await waitFor(() => expect(dialog).toHaveStyle({ left: '300px', top: '100px' }))
  const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
  if (!(backdrop instanceof HTMLElement)) throw new Error('Backdrop not found')

  fireEvent.click(backdrop)
  expect(onClose).not.toHaveBeenCalled()
  expect(screen.getByLabelText('Title')).toHaveValue('Draft title')

  fireEvent.keyDown(document, { key: 'Escape' })
  expect(onClose).toHaveBeenCalledTimes(1)
})

it('still dismisses an ordinary dialog when its backdrop is clicked', () => {
  const onClose = vi.fn()
  render(
    <Modal isOpen title="Ordinary dialog" onClose={onClose}>
      <p>Ordinary content</p>
    </Modal>,
  )
  const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
  if (!(backdrop instanceof HTMLElement)) throw new Error('Backdrop not found')

  fireEvent.click(backdrop)
  expect(onClose).toHaveBeenCalledTimes(1)
})

describe('clampFloatingPosition', () => {
  // The harness pins the visible viewport at 1024x768.
  it('keeps a position that already fits inside the margin', () => {
    expect(clampFloatingPosition(100, 80, PANEL_WIDTH, PANEL_HEIGHT)).toEqual({ left: 100, top: 80 })
  })

  it('stops each edge a margin inside the viewport', () => {
    // Right: 1024 - 480 - 8 = 536. Bottom: 768 - 640 - 8 = 120.
    expect(clampFloatingPosition(9999, 9999, PANEL_WIDTH, PANEL_HEIGHT)).toEqual({ left: 536, top: 120 })
    expect(clampFloatingPosition(-9999, -9999, PANEL_WIDTH, PANEL_HEIGHT)).toEqual({ left: 8, top: 8 })
  })

  it('keeps the leading edges visible when the panel is bigger than the viewport', () => {
    expect(clampFloatingPosition(100, 100, 2000, 2000)).toEqual({ left: 8, top: 8 })
  })
})

it('offers an explicit reset after moving and removes it after reset', async () => {
  const { dialog } = renderFloating()
  await waitFor(() => expect(dialog).toHaveStyle({ left: '300px', top: '100px' }))
  const handle = screen.getByRole('button', { name: 'Move feedback panel' })

  fireEvent.keyDown(handle, { key: 'ArrowRight' })
  const reset = screen.getByRole('button', { name: 'Reset feedback panel position' })
  fireEvent.click(reset)

  await waitFor(() => expect(dialog).toHaveStyle({ left: '300px', top: '100px' }))
  expect(screen.queryByRole('button', { name: 'Reset feedback panel position' })).not.toBeInTheDocument()
})

it('keeps Modal floating semantics distinct from the generic non-modal panel', () => {
  renderFloating()
  const dialog = screen.getByRole('dialog', { name: 'Floating feedback' })
  // Modal's floating presentation is still a dialog: it traps focus, owns the
  // overlay layer, and closes on Escape. The generic FloatingPanel used by the
  // Roll summary is a non-modal region and intentionally keeps none of these.
  expect(dialog).toHaveAttribute('role', 'dialog')
  expect(dialog).toHaveAttribute('aria-modal', 'true')
  expect(screen.getByRole('button', { name: 'Move feedback panel' })).toBeInTheDocument()
})
