/**
 * #6874: the feedback form floats over the screen it describes. From `md` up
 * the panel moves by pointer or keyboard, stays inside the viewport and keeps
 * the draft; below `md` it stays a fixed sheet. Ordinary dialogs keep their
 * centred, backdrop-dismissed behaviour.
 */
import { act, fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import BugReportModal from '../components/BugReportModal'
import Modal from '../components/Modal'
import { clampFloatingOffset } from '../hooks/useFloatingPanelPosition'
import { cast } from '../utils/cast'

// Unmoved panel box from the layout, and the viewport it lives in.
const PANEL = { left: 600, top: 400, width: 384, height: 340 }
const originalMatchMedia = window.matchMedia

// jsdom has no layout, so the visible viewport is pinned on the root element.
function setViewport(width: number, height: number) {
  Object.defineProperty(document.documentElement, 'clientWidth', { configurable: true, value: width })
  Object.defineProperty(document.documentElement, 'clientHeight', { configurable: true, value: height })
}

function stubWideScreen(isWide: boolean) {
  window.matchMedia = vi.fn((query: string) => cast<MediaQueryList>({
    matches: isWide && query.includes('min-width: 768px'),
    media: query,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    addListener: vi.fn(),
    removeListener: vi.fn(),
  }))
}

function translateOf(element: HTMLElement) {
  // The style serialiser drops a zero second value: `translate(16px)`.
  const match = /translate\((-?[\d.]+)px(?:, (-?[\d.]+)px)?\)/.exec(element.style.transform)
  return { x: Number(match?.[1] ?? 0), y: Number(match?.[2] ?? 0) }
}

function panel() {
  return screen.getByTestId('bug-report-modal')
}

beforeEach(() => {
  setViewport(1024, 768)
  // jsdom has no layout: report the panel's box where its transform puts it.
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function rect(this: HTMLElement) {
    const { x, y } = translateOf(this)
    return DOMRect.fromRect({ x: PANEL.left + x, y: PANEL.top + y, width: PANEL.width, height: PANEL.height })
  })
})

afterEach(() => {
  window.matchMedia = originalMatchMedia
  Reflect.deleteProperty(document.documentElement, 'clientWidth')
  Reflect.deleteProperty(document.documentElement, 'clientHeight')
  vi.restoreAllMocks()
})

function renderFeedback() {
  const onClose = vi.fn()
  const onSubmit = vi.fn()
  render(<BugReportModal isOpen onClose={onClose} onSubmit={onSubmit} diagnosticData={null} />)
  return { onClose, onSubmit }
}

describe('clampFloatingOffset', () => {
  const viewport = { width: 1024, height: 768 }

  it('keeps an offset that already fits', () => {
    expect(clampFloatingOffset({ x: -100, y: -50 }, PANEL, viewport)).toEqual({ x: -100, y: -50 })
  })

  it('stops each edge a margin inside the viewport', () => {
    // Right: 1024 - 8 - 384 - 600 = 32. Bottom: 768 - 8 - 340 - 400 = 20.
    expect(clampFloatingOffset({ x: 500, y: 500 }, PANEL, viewport)).toEqual({ x: 32, y: 20 })
    expect(clampFloatingOffset({ x: -900, y: -900 }, PANEL, viewport)).toEqual({ x: -592, y: -392 })
  })

  it('keeps the leading edges visible when the panel is bigger than the viewport', () => {
    expect(clampFloatingOffset({ x: 40, y: 40 }, PANEL, { width: 300, height: 200 })).toEqual({ x: -592, y: -392 })
  })
})

describe('feedback panel on a wide screen', () => {
  beforeEach(() => stubWideScreen(true))

  it('moves with the arrow keys, resets with Home and the reset button, and never leaves the viewport', async () => {
    const user = userEvent.setup()
    renderFeedback()
    screen.getByRole('button', { name: 'Move panel' }).focus()

    await user.keyboard('{ArrowLeft}{ArrowLeft}{Shift>}{ArrowUp}{/Shift}')
    expect(translateOf(panel())).toEqual({ x: -32, y: -64 })

    await user.keyboard('{Home}')
    expect(panel().style.transform).toBe('')

    await user.keyboard('{ArrowRight}{ArrowRight}{ArrowRight}{ArrowRight}')
    expect(translateOf(panel())).toEqual({ x: 32, y: 0 })

    await user.click(screen.getByRole('button', { name: 'Reset position' }))
    expect(panel().style.transform).toBe('')
    expect(screen.queryByRole('button', { name: 'Reset position' })).not.toBeInTheDocument()
  })

  it('drags by the header without touching the draft, submitting or closing', async () => {
    const user = userEvent.setup()
    const { onClose, onSubmit } = renderFeedback()
    await user.type(screen.getByLabelText('Title'), 'Cover overlaps title')
    await user.type(screen.getByLabelText('Description'), 'The roll card cover covers the title')

    const handle = screen.getByTestId('modal-drag-handle')
    fireEvent.pointerDown(handle, { pointerId: 1, button: 0, clientX: 700, clientY: 420 })
    fireEvent.pointerMove(handle, { pointerId: 1, clientX: 400, clientY: 300 })
    fireEvent.pointerUp(handle, { pointerId: 1, clientX: 400, clientY: 300 })
    fireEvent.click(handle)
    expect(translateOf(panel())).toEqual({ x: -300, y: -120 })

    // A later move by another pointer does nothing once the drag has ended.
    fireEvent.pointerMove(handle, { pointerId: 1, clientX: 0, clientY: 0 })
    expect(translateOf(panel())).toEqual({ x: -300, y: -120 })

    expect(screen.getByLabelText('Title')).toHaveValue('Cover overlaps title')
    expect(screen.getByLabelText('Description')).toHaveValue('The roll card cover covers the title')
    expect(onSubmit).not.toHaveBeenCalled()
    expect(onClose).not.toHaveBeenCalled()
  })

  it('clamps a drag past the edge and re-clamps when the window shrinks', () => {
    renderFeedback()
    const handle = screen.getByTestId('modal-drag-handle')
    fireEvent.pointerDown(handle, { pointerId: 2, button: 0, clientX: 700, clientY: 420 })
    fireEvent.pointerMove(handle, { pointerId: 2, clientX: 2000, clientY: 2000 })
    fireEvent.pointerUp(handle, { pointerId: 2 })
    expect(translateOf(panel())).toEqual({ x: 32, y: 20 })

    act(() => {
      setViewport(900, 700)
      window.dispatchEvent(new Event('resize'))
    })
    // 900 - 8 - 384 - 600 = -92; 700 - 8 - 340 - 400 = -48.
    expect(translateOf(panel())).toEqual({ x: -92, y: -48 })
  })

  it('does not start a drag from the close button', async () => {
    const user = userEvent.setup()
    const { onClose } = renderFeedback()
    const close = screen.getByRole('button', { name: /close modal/i })
    fireEvent.pointerDown(close, { pointerId: 3, button: 0, clientX: 900, clientY: 420 })
    fireEvent.pointerMove(screen.getByTestId('modal-drag-handle'), { pointerId: 3, clientX: 100, clientY: 100 })
    expect(panel().style.transform).toBe('')
    await user.click(close)
    expect(onClose).toHaveBeenCalledOnce()
  })

  it('keeps the draft when the clear backdrop is clicked, and still closes on Escape', async () => {
    const user = userEvent.setup()
    const { onClose } = renderFeedback()
    await user.type(screen.getByLabelText('Title'), 'Still here')
    const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
    if (!(backdrop instanceof HTMLElement)) throw new Error('Backdrop not found')
    expect(backdrop.className).not.toContain('surface-glass')

    await user.click(backdrop)
    expect(onClose).not.toHaveBeenCalled()
    expect(screen.getByLabelText('Title')).toHaveValue('Still here')

    await user.keyboard('{Escape}')
    expect(onClose).toHaveBeenCalledOnce()
  })

  it('leaves ordinary dialogs fixed and backdrop-dismissed', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    render(<Modal isOpen title="Plain" onClose={onClose}><p>Body</p></Modal>)
    expect(screen.queryByRole('button', { name: 'Move panel' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('modal-drag-handle')).not.toBeInTheDocument()
    const backdrop = document.querySelector('[data-overlay-root="true"] [aria-hidden="true"]')
    if (!(backdrop instanceof HTMLElement)) throw new Error('Backdrop not found')
    await user.click(backdrop)
    expect(onClose).toHaveBeenCalledOnce()
  })
})

describe('feedback panel on a phone', () => {
  beforeEach(() => stubWideScreen(false))

  it('stays a compact sheet with no move controls', () => {
    renderFeedback()
    expect(screen.queryByRole('button', { name: 'Move panel' })).not.toBeInTheDocument()
    expect(screen.queryByTestId('modal-drag-handle')).not.toBeInTheDocument()
    expect(panel().className).toContain('max-h-[min(70dvh,36rem)]')
    expect(panel().className).not.toContain('h-[calc(100dvh-1rem)]')
  })
})
