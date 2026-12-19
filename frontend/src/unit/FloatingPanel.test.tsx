import { cleanup, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import FloatingPanel from '../components/FloatingPanel'

const PANEL_WIDTH = 480
const PANEL_HEIGHT = 320

let restoreMediaQuery: () => void
let restoreRect: () => void

/** The floating panel positions on desktop (md+); phones keep a compact sheet. */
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

/** jsdom has no layout engine; the panel reports its inline position and a stable size. */
function installPanelRect() {
  return vi
    .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
    .mockImplementation(function (this: unknown) {
      const element = this instanceof HTMLElement ? this : null
      const isPanel = element?.getAttribute('role') === 'region'
      const left = isPanel && element.style.left ? Number.parseFloat(element.style.left) : isPanel ? 300 : 0
      const top = isPanel && element.style.top ? Number.parseFloat(element.style.top) : isPanel ? 100 : 0
      const width = isPanel ? PANEL_WIDTH : 32
      const height = isPanel ? PANEL_HEIGHT : 32
      // SAFETY: the mock supplies the DOMRect fields the floating position
      // code reads (x/y/left/top/width/height/right/bottom/toJSON).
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
    <FloatingPanel isOpen title="Last read" onClose={onClose} data-testid="last-read-floating-panel">
      <p data-testid="panel-body">Summary content</p>
    </FloatingPanel>,
  )
  return {
    panel: screen.getByTestId('last-read-floating-panel'),
    body: screen.getByTestId('panel-body'),
    onClose,
  }
}

describe('FloatingPanel (non-modal summary shell)', () => {
  it('renders a translucent region panel, not a modal dialog', () => {
    const { panel } = renderFloating()
    expect(panel).toHaveClass('surface-floating')
    expect(panel).not.toHaveClass('surface-modal')
    expect(panel).toHaveAttribute('role', 'region')
    expect(panel).not.toHaveAttribute('aria-modal')
    expect(panel).toHaveAttribute('aria-label', 'Last read')
    expect(screen.getByText('Summary content')).toBeInTheDocument()
  })

  it('uses generic move labels, not the feedback panel label', () => {
    renderFloating()
    expect(screen.getByRole('button', { name: 'Move panel' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Move feedback panel' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Close panel' })).toBeInTheDocument()
  })

  it('drags the panel inside the viewport without closing it', async () => {
    const { panel, onClose } = renderFloating()
    await waitFor(() => expect(panel).toHaveStyle({ left: '300px', top: '100px' }))
    const handle = screen.getByRole('button', { name: 'Move panel' })

    fireEvent.pointerDown(handle, { pointerId: 1, button: 0, clientX: 400, clientY: 150 })
    fireEvent.pointerMove(handle, { pointerId: 1, clientX: 500, clientY: 250 })
    fireEvent.pointerUp(handle, { pointerId: 1 })

    // Panel height 320, viewport 768: max top is 440, so no vertical clamp at 200.
    expect(panel).toHaveStyle({ left: '400px', top: '200px' })
    expect(onClose).not.toHaveBeenCalled()
  })

  it('repositions with the keyboard, clamps after resize, and resets with Home', async () => {
    const { panel } = renderFloating()
    await waitFor(() => expect(panel).toHaveStyle({ left: '300px', top: '100px' }))
    const handle = screen.getByRole('button', { name: 'Move panel' })
    handle.focus()

    fireEvent.keyDown(handle, { key: 'ArrowLeft' })
    expect(panel).toHaveStyle({ left: '288px', top: '100px' })

    fireEvent.keyDown(handle, { key: 'ArrowDown', shiftKey: true })
    // Step of 40 reaches top 140, well within the 440px max top.
    expect(panel).toHaveStyle({ left: '288px', top: '140px' })

    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 600 })
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 400 })
    fireEvent(window, new Event('resize'))
    // Horizontal clamp: 600 - 480 - 8 = 112. The panel is pulled back from the
    // right edge; vertical position is likewise pulled into the visible band.
    await waitFor(() => expect(panel).toHaveStyle({ left: '112px' }))
    expect(Number(panel.style.top.replace('px', ''))).toBeLessThanOrEqual(400 - 320)

    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 })
    Object.defineProperty(window, 'innerHeight', { configurable: true, value: 768 })
    fireEvent.keyDown(handle, { key: 'Home' })
    await waitFor(() => expect(panel).toHaveStyle({ left: '300px', top: '100px' }))
  })

  it('offers an explicit reset after moving and removes it after reset', async () => {
    const { panel } = renderFloating()
    await waitFor(() => expect(panel).toHaveStyle({ left: '300px', top: '100px' }))
    const handle = screen.getByRole('button', { name: 'Move panel' })

    fireEvent.keyDown(handle, { key: 'ArrowRight' })
    const reset = screen.getByRole('button', { name: 'Reset panel position' })
    fireEvent.click(reset)

    await waitFor(() => expect(panel).toHaveStyle({ left: '300px', top: '100px' }))
    expect(screen.queryByRole('button', { name: 'Reset panel position' })).not.toBeInTheDocument()
  })

  it('closes on the Close button but not on Escape or a stray click', async () => {
    const { panel, onClose } = renderFloating()
    await waitFor(() => expect(panel).toHaveStyle({ left: '300px', top: '100px' }))

    // The floating panel has no inert backdrop click target that dismisses it;
    // the panel body itself remains clickable without closing.
    fireEvent.click(screen.getByTestId('panel-body'))
    expect(onClose).not.toHaveBeenCalled()
    expect(panel).toBeInTheDocument()

    // Escape carries no modal dismissal semantics for a non-modal summary.
    fireEvent.keyDown(document, { key: 'Escape' })
    expect(onClose).not.toHaveBeenCalled()
    expect(panel).toBeInTheDocument()

    await screen.findByRole('button', { name: 'Close panel' }).then((button) => {
      fireEvent.click(button)
    })
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('keeps the overlay wrapper click-through so the page behind stays usable', () => {
    renderFloating()
    const root = document.getElementById('comic-pile-overlay-root-dialog')
    expect(root).not.toBeNull()
    const wrapper = root!.firstElementChild
    if (!(wrapper instanceof HTMLElement)) throw new Error('overlay wrapper not found')
    // The non-modal summary has no backdrop: no dimmed click shield.
    expect(wrapper.querySelector('div[aria-hidden="true"]')).toBeNull()
    // Inline `none` outranks the overlay root's direct-child pointer-events
    // rule, so clicks reach the Roll workspace behind the panel.
    expect(wrapper.style.pointerEvents).toBe('none')

    const panel = screen.getByTestId('last-read-floating-panel')
    expect(panel.style.pointerEvents).toBe('auto')
  })

  it('does not trap focus: the panel carries no auto-focus and no dialog role', () => {
    renderFloating()
    const panel = screen.getByTestId('last-read-floating-panel')
    expect(panel).not.toHaveAttribute('role', 'dialog')
    expect(document.activeElement).not.toBe(panel)
    expect(panel.querySelector('[autofocus]')).toBeNull()
  })
})
