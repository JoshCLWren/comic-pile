/**
 * Issue #7234: one browser-local launch context per accepted die activation.
 * Pointer/touch coordinates are normalized to the die box, keyboard/assistive
 * activation is neutral, and every activation gets fresh entropy. The context
 * never leaves the browser: the roll request itself remains argument-free.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'
import type { DiceLaunchContext } from '../components/diceTypes'

function renderButton(onRoll: (launch: DiceLaunchContext) => void) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <RollDiceButton sides={6} value={3} isRolling={false} hasRolled onRoll={onRoll} />
    </QueryClientProvider>,
  )
  const button = screen.getByTestId('main-die-3d')
  vi.spyOn(button, 'getBoundingClientRect').mockReturnValue({
    left: 100, top: 200, width: 400, height: 300, right: 500, bottom: 500, x: 100, y: 200,
    toJSON: () => ({}),
  } as DOMRect)
  return button
}

const seedFor = (value: number) => Math.floor(value * 0x100000000)

describe('roll launch context (#7234)', () => {
  afterEach(() => vi.restoreAllMocks())

  it('captures and normalizes the touch/activation point inside the die box', () => {
    const onRoll = vi.fn()
    const button = renderButton(onRoll)
    vi.spyOn(Math, 'random').mockReturnValue(0.5)

    fireEvent.pointerDown(button, { pointerType: 'touch', button: 0, clientX: 200, clientY: 275 })
    // The synthesized click often carries a stale or origin-only point.
    fireEvent.click(button, { detail: 1, clientX: 0, clientY: 0 })

    expect(onRoll).toHaveBeenCalledExactlyOnceWith({ x: -0.5, y: -0.5, seed: seedFor(0.5) })
  })

  it('varies the seed on a repeat press at the identical point', () => {
    const onRoll = vi.fn()
    const button = renderButton(onRoll)
    const random = vi.spyOn(Math, 'random')

    for (const value of [0.5, 0.75]) {
      random.mockReturnValue(value)
      fireEvent.pointerDown(button, { pointerType: 'mouse', button: 0, clientX: 300, clientY: 350 })
      fireEvent.click(button, { detail: 1, clientX: 300, clientY: 350 })
    }

    console.log('CALLS', onRoll.mock.calls)
    expect(onRoll).toHaveBeenCalledTimes(2)
    expect(onRoll.mock.calls[0][0]).toEqual({ x: 0, y: 1, seed: seedFor(0.5) })
    expect(onRoll.mock.calls[1][0]).toEqual({ x: 0, y: 1, seed: seedFor(0.75) })
    expect(onRoll.mock.calls[0][0].seed).not.toBe(onRoll.mock.calls[1][0].seed)
  })

  it('uses neutral coordinates and fresh entropy for keyboard/assistive activation', () => {
    const onRoll = vi.fn()
    const button = renderButton(onRoll)
    vi.spyOn(Math, 'random').mockReturnValueOnce(0.25).mockReturnValueOnce(0.9)

    fireEvent.keyDown(button, { key: 'Enter' })
    fireEvent.click(button, { detail: 0 })

    expect(onRoll).toHaveBeenCalledTimes(2)
    expect(onRoll.mock.calls[0][0]).toEqual({ x: 0, y: 0, seed: seedFor(0.25) })
    expect(onRoll.mock.calls[1][0]).toEqual({ x: 0, y: 0, seed: seedFor(0.9) })
  })
})
