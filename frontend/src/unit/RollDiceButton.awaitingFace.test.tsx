/**
 * #7413: the Roll hint tells the truth about a late face. Inside the 500 ms
 * throw budget it says "Rolling…". After the budget, with no face yet, it says
 * that it waits for the result. Reduced motion says so at once. The face, the
 * end of the roll and a new roll each reset it. Fake timers only.
 */
import { act, render, screen } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import type { Dice3DProps, DiceSpinCommand } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

function StubDie(_props: Dice3DProps) {
  return null
}

const WAITING = 'Waiting for the result…'

function button(isRolling: boolean, spin: DiceSpinCommand | null = null, reducedMotion = false) {
  return (
    <RollDiceButton
      sides={6}
      value={1}
      isRolling={isRolling}
      hasRolled={false}
      spin={spin}
      reducedMotion={reducedMotion}
      DieRenderer={StubDie}
      onRoll={vi.fn()}
    />
  )
}

function hint() {
  return screen.getByTestId('roll-dice-caption').querySelector('.roll-dice-hint')
}

describe('Roll hint for a late face (#7413)', () => {
  beforeEach(() => { vi.useFakeTimers() })
  afterEach(() => { vi.useRealTimers() })

  it('says Rolling inside the budget and waiting after it, until the face arrives', () => {
    const { rerender } = render(button(true))
    expect(hint()).toHaveTextContent('Rolling…')
    act(() => { vi.advanceTimersByTime(SPIN_DURATION_MS - 1) })
    expect(hint()).toHaveTextContent('Rolling…')
    expect(hint()).not.toHaveAttribute('data-awaiting-face')
    act(() => { vi.advanceTimersByTime(1) })
    expect(hint()).toHaveTextContent(WAITING)
    expect(hint()).toHaveAttribute('data-awaiting-face', 'true')

    // The face arrives: the die lands, so the hint is no longer waiting.
    rerender(button(true, { token: 7, face: 3 }))
    expect(hint()).toHaveTextContent('Rolling…')
    rerender(button(false, { token: 7, face: 3 }))
    expect(hint()).toHaveTextContent('Tap or click to roll')
  })

  it('starts a new budget for each roll', () => {
    const { rerender } = render(button(true))
    act(() => { vi.advanceTimersByTime(SPIN_DURATION_MS - 100) })
    rerender(button(false))
    rerender(button(true))
    act(() => { vi.advanceTimersByTime(SPIN_DURATION_MS - 1) })
    expect(hint()).toHaveTextContent('Rolling…')
    act(() => { vi.advanceTimersByTime(1) })
    expect(hint()).toHaveTextContent(WAITING)
  })

  it('says waiting at once under reduced motion', () => {
    render(button(true, null, true))
    expect(hint()).toHaveTextContent(WAITING)
  })
})
