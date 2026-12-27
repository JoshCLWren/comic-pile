/**
 * #7522: the hint says "Rolling…" for as long as the die rolls. Only a very late
 * face says so and offers a retry. Fake timers only.
 */
import { act, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PENDING_AFTER_MS } from '../components/diceThrow'
import type { Dice3DProps, DiceSpinCommand } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

function StubDie(_props: Dice3DProps) {
  return null
}

const onRetry = vi.fn()
const WAITING = 'Still finding your comic…'

function button(isRolling: boolean, spin: DiceSpinCommand | null = null) {
  return (
    <RollDiceButton
      sides={6}
      value={1}
      isRolling={isRolling}
      hasRolled={false}
      spin={spin}
      DieRenderer={StubDie}
      onRoll={vi.fn()}
      onRetry={onRetry}
    />
  )
}

function hint() {
  return screen.getByTestId('roll-dice-caption').querySelector('.roll-dice-hint')
}

describe('Roll hint for a late face (#7522)', () => {
  beforeEach(() => { vi.useFakeTimers() })
  afterEach(() => { vi.useRealTimers() })

  it('says Rolling through the wait and offers a retry after it, until the face arrives', () => {
    const { rerender } = render(button(true))
    expect(hint()).toHaveTextContent('Rolling…')
    act(() => { vi.advanceTimersByTime(PENDING_AFTER_MS - 1) })
    expect(hint()).toHaveTextContent('Rolling…')
    expect(hint()).not.toHaveAttribute('data-awaiting-face')
    act(() => { vi.advanceTimersByTime(1) })
    expect(hint()).toHaveTextContent(WAITING)
    expect(hint()).toHaveAttribute('data-awaiting-face', 'true')
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    expect(onRetry).toHaveBeenCalledOnce()

    // The face arrives: the die lands, so the hint is no longer waiting.
    rerender(button(true, { token: 7, face: 3 }))
    expect(hint()).toHaveTextContent('Rolling…')
    rerender(button(false, { token: 7, face: 3 }))
    expect(hint()).toHaveTextContent('Tap the die to roll')
  })

  it('starts a new wait for each roll', () => {
    const { rerender } = render(button(true))
    act(() => { vi.advanceTimersByTime(PENDING_AFTER_MS - 100) })
    rerender(button(false))
    rerender(button(true))
    act(() => { vi.advanceTimersByTime(PENDING_AFTER_MS - 1) })
    expect(hint()).toHaveTextContent('Rolling…')
    act(() => { vi.advanceTimersByTime(1) })
    expect(hint()).toHaveTextContent(WAITING)
  })
})
