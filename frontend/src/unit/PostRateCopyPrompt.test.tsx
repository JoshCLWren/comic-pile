import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { PostRateCopyPrompt, type PostRateReference } from '../pages/RollPage/components/PostRateCopyPrompt'
import type { RollReadNextDestination } from '../services/rollResourcesApi'

const reference: PostRateReference = {
  title: 'B.P.R.D.: War on Frogs',
  issueNumber: '4',
  rating: 4,
}

function renderPrompt(
  overrides?: {
    reference?: PostRateReference | null
    onDismiss?: () => void
    onUndo?: () => void
    undoPending?: boolean
    canUndo?: boolean
    readNext?: RollReadNextDestination | null
    onReadNext?: (destination: RollReadNextDestination) => void
    embedded?: boolean
  },
) {
  const props = {
    reference,
    onDismiss: vi.fn(),
    ...overrides,
  }
  render(<PostRateCopyPrompt {...props} />)
  return props
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('PostRateCopyPrompt', () => {
  it('renders nothing when no reference is provided', () => {
    renderPrompt({ reference: null })
    expect(screen.queryByTestId('post-rate-copy-prompt')).not.toBeInTheDocument()
  })

  it('names the rated comic and score to confirm what will be copied', () => {
    renderPrompt()
    expect(screen.getByTestId('post-rate-copy-prompt')).toHaveTextContent(
      'You just rated B.P.R.D.: War on Frogs 4 a 4/5.',
    )
    expect(screen.getByText('Copies “B.P.R.D.: War on Frogs 4”')).toBeInTheDocument()
  })

  it('drops its own card chrome when embedded in the floating summary shell', () => {
    renderPrompt({ embedded: true })

    const prompt = screen.getByTestId('post-rate-copy-prompt')
    // Inside FloatingPanel the shell's surface-floating is the single
    // translucent surface; the prompt adds no border, background or padding.
    expect(prompt).toHaveClass('w-full', 'min-w-0')
    expect(prompt).not.toHaveClass('rounded-2xl')
    expect(prompt).not.toHaveClass('border')
    expect(prompt).not.toHaveClass('shadow-lg')
    expect(prompt).not.toHaveClass('bg-[var(--theme-bg-panel)]')
  })

  it('shows the retained card cover at compact size without changing its URL', () => {
    const coverUrl = 'https://images.example.test/bprd-4.jpg'

    renderPrompt({ reference: { ...reference, coverUrl } })

    const frame = screen.getByTestId('post-rate-cover')
    expect(frame).toHaveClass('h-16', 'w-12')
    const image = frame.querySelector('img')
    expect(image).toHaveAttribute('src', coverUrl)
    expect(image).toHaveAttribute('alt', 'B.P.R.D.: War on Frogs 4 cover')
  })

  it('uses the shared no-cover placeholder when no cover was retained', () => {
    renderPrompt({ reference: { ...reference, coverUrl: null } })

    expect(screen.getByTestId('post-rate-cover-placeholder')).toHaveTextContent('No cover')
    expect(screen.getByTestId('post-rate-cover').querySelector('img')).toBeNull()
  })

  it('falls back to the shared placeholder when the retained cover fails to load', () => {
    renderPrompt({ reference: { ...reference, coverUrl: 'https://images.example.test/broken.jpg' } })

    const image = screen.getByTestId('post-rate-cover').querySelector('img')
    expect(image).not.toBeNull()
    fireEvent.error(image!)
    expect(screen.getByTestId('post-rate-cover-placeholder')).toHaveTextContent('No cover')
  })

  it('copies the same title + issue string the pre-rate control uses', async () => {
    const user = userEvent.setup()
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)

    renderPrompt()
    await user.click(
      screen.getByRole('button', { name: 'Copy B.P.R.D.: War on Frogs 4' }),
    )

    expect(writeText).toHaveBeenCalledWith('B.P.R.D.: War on Frogs 4')
    expect(screen.getByText('Copied')).toBeInTheDocument()
  })

  it('keeps the issue number with its own formatting when copying', async () => {
    const user = userEvent.setup()
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)

    renderPrompt({ reference: { title: 'Cable', issueNumber: '#62', rating: 5 } })
    await user.click(screen.getByRole('button', { name: 'Copy Cable #62' }))

    expect(writeText).toHaveBeenCalledWith('Cable #62')
  })

  it('shows a retry path when clipboard writing fails', async () => {
    const user = userEvent.setup()
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('clipboard denied'))

    renderPrompt()
    await user.click(
      screen.getByRole('button', { name: 'Copy B.P.R.D.: War on Frogs 4' }),
    )

    expect(screen.getByRole('button', { name: 'Copy B.P.R.D.: War on Frogs 4' })).toHaveTextContent(
      'Retry copy',
    )
    expect(screen.getByText(/Copy failed/)).toBeInTheDocument()
    expect(screen.getByText(/Copy failed/).getAttribute('role')).toBe('status')

    vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValueOnce(undefined)
    await user.click(
      screen.getByRole('button', { name: 'Copy B.P.R.D.: War on Frogs 4' }),
    )
    expect(screen.getByText('Copied')).toBeInTheDocument()
  })

  it('dismisses on the Dismiss action and is keyboard accessible', async () => {
    const user = userEvent.setup()
    const props = renderPrompt()

    const dismissButton = screen.getByRole('button', { name: 'Dismiss rating saved notice' })
    dismissButton.focus()
    expect(document.activeElement).toBe(dismissButton)

    await user.click(dismissButton)
    expect(props.onDismiss).toHaveBeenCalledTimes(1)
  })

  it('offers undo directly on the notice instead of burying it in History', async () => {
    const user = userEvent.setup()
    const props = renderPrompt({ canUndo: true, onUndo: vi.fn() })

    const undoButton = screen.getByRole('button', { name: 'Undo this rating' })
    expect(undoButton).toHaveTextContent('Undo rating')
    expect(undoButton).not.toBeDisabled()

    await user.click(undoButton)
    expect(props.onUndo).toHaveBeenCalledTimes(1)
  })

  it('withholds undo when the page says there is nothing to undo', () => {
    renderPrompt({ canUndo: false, onUndo: vi.fn() })
    expect(screen.queryByRole('button', { name: 'Undo this rating' })).not.toBeInTheDocument()
  })

  it('locks the undo action while the page-owned mutation is pending', async () => {
    const user = userEvent.setup()
    const props = renderPrompt({ canUndo: true, onUndo: vi.fn(), undoPending: true })

    const undoButton = screen.getByRole('button', { name: 'Undo this rating' })
    expect(undoButton).toHaveTextContent('Undoing...')
    expect(undoButton).toBeDisabled()

    await user.click(undoButton)
    expect(props.onUndo).not.toHaveBeenCalled()
  })

  it('offers Read Next naming the destination and opens it on click (#8337)', async () => {
    const user = userEvent.setup()
    const destination: RollReadNextDestination = {
      thread_id: 1,
      issue_id: 11,
      thread_title: 'Supergirl: Woman of Tomorrow',
      issue_number: '8',
      kind: 'same_series',
    }
    const props = renderPrompt({
      canUndo: true,
      onUndo: vi.fn(),
      readNext: destination,
      onReadNext: vi.fn(),
    })

    const button = screen.getByRole('button', {
      name: 'Read next: Supergirl: Woman of Tomorrow #8',
    })
    expect(button).toHaveClass('w-full', 'min-h-11')
    // Copy, undo and dismiss survive beside the new action.
    expect(screen.getByRole('button', { name: /Copy/ })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Undo this rating' })).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Dismiss rating saved notice' }),
    ).toBeInTheDocument()

    await user.click(button)
    expect(props.onReadNext).toHaveBeenCalledWith(destination)
  })

  it('identifies a cross-series prerequisite as the actual destination (#8337)', () => {
    renderPrompt({
      readNext: {
        thread_id: 2,
        issue_id: 20,
        thread_title: 'Other Series',
        issue_number: '#1',
        kind: 'prerequisite',
      },
      onReadNext: vi.fn(),
    })

    expect(
      screen.getByRole('button', { name: 'Read next: Other Series #1' }),
    ).toBeInTheDocument()
    expect(screen.getByText('Read this first in your reading order.')).toBeInTheDocument()
  })

  it('omits Read Next when no eligible continuation exists (#8337)', () => {
    renderPrompt({ readNext: null, onReadNext: vi.fn() })
    expect(screen.queryByTestId('post-rate-read-next')).not.toBeInTheDocument()
  })
})