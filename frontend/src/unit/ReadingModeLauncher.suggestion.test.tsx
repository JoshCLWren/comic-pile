import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ReadingModeLauncher from '../components/ReadingModeLauncher'
import type { ReadingModeState } from '../types'

/**
 * Suggestion surface behavior for the reading-mode launcher (#6454).
 *
 * The suggestion is a polite status region that opens the quiz or dismisses
 * itself through the shared reading-mode service. These tests pin that
 * behavior and the quiet secondary treatment of the dismissal control, not any
 * decoration string.
 */
const hoisted = vi.hoisted(() => {
  let modeState: ReadingModeState | null = null
  return {
    getState: (): ReadingModeState | null => modeState,
    setState: (next: ReadingModeState | null) => { modeState = next },
    dismiss: vi.fn(),
  }
})

vi.mock('../services/readingMode', () => ({
  getReadingMode: vi.fn(async () => hoisted.getState()),
  dismissReadingModeSuggestion: hoisted.dismiss,
  getQuizQuestions: vi.fn(() => []),
  setReadingModeFromQuiz: vi.fn(),
}))

vi.mock('../config/features', () => ({
  FEATURES: { readingModeQuiz: true },
}))

const suggested: ReadingModeState = {
  bandwidth: null,
  intent: null,
  source: null,
  suggested: true,
}

const dismissed: ReadingModeState = { ...suggested, suggested: false }

beforeEach(() => {
  hoisted.setState(suggested)
  hoisted.dismiss.mockReset()
  hoisted.dismiss.mockResolvedValue(dismissed)
})

afterEach(() => {
  vi.clearAllMocks()
})

describe('ReadingModeLauncher suggestion surface (#6454)', () => {
  it('announces the suggestion politely and opens the quiz from it', async () => {
    const user = userEvent.setup()
    render(<ReadingModeLauncher />)

    const suggestion = await screen.findByTestId('reading-mode-suggestion')
    expect(suggestion).toHaveAttribute('role', 'status')
    expect(suggestion).toHaveTextContent('Not sure what to read?')

    await user.click(screen.getByTestId('reading-mode-suggestion-take'))
    expect(await screen.findByTestId('reading-mode-quiz')).toBeInTheDocument()
  })

  it('dismisses the suggestion through the shared service', async () => {
    const user = userEvent.setup()
    render(<ReadingModeLauncher />)

    await user.click(await screen.findByTestId('reading-mode-suggestion-dismiss'))

    expect(hoisted.dismiss).toHaveBeenCalledTimes(1)
    await waitFor(() =>
      expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument(),
    )
    // The launcher entry stays reachable after a dismissal.
    expect(screen.getByTestId('open-reading-mode-quiz')).toBeInTheDocument()
  })

  it('keeps the dismissal control disabled while its request is in flight', async () => {
    let resolveDismiss: (state: ReadingModeState) => void = () => {}
    hoisted.dismiss.mockImplementation(
      () => new Promise<ReadingModeState>((resolve) => { resolveDismiss = resolve }),
    )
    const user = userEvent.setup()
    render(<ReadingModeLauncher />)

    const dismiss = await screen.findByTestId('reading-mode-suggestion-dismiss')
    await user.click(dismiss)
    expect(dismiss).toBeDisabled()

    resolveDismiss(dismissed)
    await waitFor(() =>
      expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument(),
    )
  })

  it('renders no suggestion until the server flags one', async () => {
    hoisted.setState(null)
    render(<ReadingModeLauncher />)

    expect(await screen.findByTestId('open-reading-mode-quiz')).toBeInTheDocument()
    expect(screen.queryByTestId('reading-mode-suggestion')).not.toBeInTheDocument()
  })
})
