import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import type { AxiosAdapter } from 'axios'
import { useState } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import ReadingModeQuiz from '../components/ReadingModeQuiz'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { ReadingModeState } from '../types'

const resolved: ReadingModeState = {
  bandwidth: 'deep',
  intent: 'explore',
  source: 'quiz',
  suggested: false,
}

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let savedBodies: string[] = []

beforeEach(() => {
  savedBodies = []
  ledger = installNetworkLedger(api, {
    handlers: { 'PUT /api/v2/reading-mode': () => ({ data: resolved }) },
  })
  // SAFETY: the ledger installs an axios adapter on the client it is given.
  const ledgerAdapter = api.defaults.adapter as AxiosAdapter
  api.defaults.adapter = config => {
    if (config.method === 'put' && config.url === '/v2/reading-mode') savedBodies.push(String(config.data))
    return ledgerAdapter(config)
  }
})

afterEach(() => {
  expect(ledger.unhandled().filter(request => request !== 'GET /api/v2/auth/csrf')).toEqual([])
  api.defaults.adapter = originalAdapter
})

function quizSaves() {
  return ledger.requests().filter(request => request.method === 'PUT' && request.path === '/api/v2/reading-mode')
}

function Harness({ onComplete }: { onComplete?: (s: ReadingModeState) => void }) {
  const [open, setOpen] = useState(true)
  return (
    <ReadingModeQuiz
      isOpen={open}
      onClose={() => setOpen(false)}
      onComplete={onComplete}
    />
  )
}

it('completes the two-question flow and records source quiz', async () => {
  const user = userEvent.setup()
  const onComplete = vi.fn()
  render(<Harness onComplete={onComplete} />)

  // Question 1
  expect(screen.getByText('How much brain do you have right now?')).toBeInTheDocument()
  await user.click(screen.getByTestId('quiz-answer-brainpower-substantial'))
  await user.click(screen.getByTestId('reading-mode-quiz-next'))

  // Question 2
  expect(screen.getByText('What kind of pick sounds good?')).toBeInTheDocument()
  await user.click(screen.getByTestId('quiz-answer-pick-explore'))
  await user.click(screen.getByTestId('reading-mode-quiz-next'))

  await waitFor(() => expect(onComplete).toHaveBeenCalledWith(resolved))
  expect(quizSaves()).toHaveLength(1)
  expect(savedBodies.map(body => JSON.parse(body))).toEqual([{
    answers: { brainpower: 'substantial', pick: 'explore' },
    source: 'quiz',
  }])
})

it('cannot advance without selecting an answer', async () => {
  const user = userEvent.setup()
  render(<Harness />)

  // SAFETY: the selector matches only the control the component rendered
  const next = screen.getByTestId('reading-mode-quiz-next') as HTMLButtonElement
  expect(next.disabled).toBe(true)
  await user.click(next)
  expect(quizSaves()).toEqual([])
  // Still on question 1
  expect(screen.getByText('How much brain do you have right now?')).toBeInTheDocument()
})

it('cancel on the first question closes without submitting', async () => {
  const user = userEvent.setup()
  const onClose = vi.fn()
  render(
    <ReadingModeQuiz isOpen onClose={onClose} />
  )

  await user.click(screen.getByTestId('reading-mode-quiz-back'))
  expect(onClose).toHaveBeenCalled()
  expect(quizSaves()).toEqual([])
})

it('back returns to the previous question', async () => {
  const user = userEvent.setup()
  render(<Harness />)

  await user.click(screen.getByTestId('quiz-answer-brainpower-easy'))
  await user.click(screen.getByTestId('reading-mode-quiz-next'))
  expect(screen.getByText('What kind of pick sounds good?')).toBeInTheDocument()

  await user.click(screen.getByTestId('reading-mode-quiz-back'))
  expect(screen.getByText('How much brain do you have right now?')).toBeInTheDocument()
})

it('exposes accessible radio semantics for answers', async () => {
  render(<Harness />)
  const options = screen.getAllByRole('radio')
  expect(options).toHaveLength(3)
  fireEvent.click(options[0])
  expect(options[0]).toHaveAttribute('aria-checked', 'true')
})

it('selects an answer from the keyboard and enables advancing', async () => {
  const user = userEvent.setup()
  render(<Harness />)

  // SAFETY: the selector matches only the control the component rendered
  const next = screen.getByTestId('reading-mode-quiz-next') as HTMLButtonElement
  expect(next).toBeDisabled()

  const options = screen.getAllByRole('radio')
  options[0].focus()
  expect(options[0]).toHaveFocus()
  await user.keyboard('{Enter}')

  expect(options[0]).toHaveAttribute('aria-checked', 'true')
  expect(next).not.toBeDisabled()
})

it('keeps the dialog one step away from closing on the last question', async () => {
  const user = userEvent.setup()
  const onClose = vi.fn()
  const onComplete = vi.fn()
  render(<ReadingModeQuiz isOpen onClose={onClose} onComplete={onComplete} />)

  await user.click(screen.getByTestId('quiz-answer-brainpower-easy'))
  await user.click(screen.getByTestId('reading-mode-quiz-next'))
  await user.click(screen.getByTestId('quiz-answer-pick-familiar'))

  // The final action is the affirmative one; the secondary control steps back.
  const next = screen.getByTestId('reading-mode-quiz-next')
  expect(next).toHaveTextContent('Set my mode')
  const back = screen.getByTestId('reading-mode-quiz-back')
  expect(back).toHaveTextContent('Back')

  await user.click(back)
  expect(screen.getByText('How much brain do you have right now?')).toBeInTheDocument()
  expect(onClose).not.toHaveBeenCalled()
})
