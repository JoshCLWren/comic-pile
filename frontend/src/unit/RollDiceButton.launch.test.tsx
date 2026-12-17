/**
 * Issue #7234: activation captures a browser-local launch context (normalized
 * pointer coordinates + fresh entropy) that shapes the throw only; keyboard
 * and assistive activation use neutral coordinates with fresh entropy.
 */
import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { DiceRollLaunch } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'
import { cast } from '../utils/cast'

function renderButton(onRoll: (launch: DiceRollLaunch) => void) {
  render(
    <RollDiceButton
      sides={6}
      value={1}
      isRolling={false}
      hasRolled={false}
      onRoll={onRoll}
    />,
  )
  return screen.getByTestId('main-die-3d')
}

afterEach(() => {
  vi.restoreAllMocks()
})

describe('RollDiceButton launch context (#7234)', () => {
  it('normalizes local pointer coordinates and reseeds a repeat click at the same spot', () => {
    const onRoll = vi.fn<(launch: DiceRollLaunch) => void>()
    const button = renderButton(onRoll)
    const rect = cast<DOMRect>({
      left: 50,
      top: 20,
      width: 100,
      height: 80,
      right: 150,
      bottom: 100,
      x: 50,
      y: 20,
      toJSON: () => ({}),
    })
    vi.spyOn(button, 'getBoundingClientRect').mockReturnValue(rect)

    fireEvent.click(button, { clientX: 75, clientY: 40, detail: 1 })
    fireEvent.click(button, { clientX: 75, clientY: 40, detail: 1 })

    expect(onRoll).toHaveBeenCalledTimes(2)
    const first = onRoll.mock.calls[0]?.[0]
    const second = onRoll.mock.calls[1]?.[0]
    expect(first?.pointerX).toBeCloseTo(0.25)
    expect(first?.pointerY).toBeCloseTo(0.25)
    expect(second?.pointerX).toBeCloseTo(0.25)
    expect(second?.pointerY).toBeCloseTo(0.25)
    expect(second?.seed).not.toBe(first?.seed)
  })

  it('captures a touch tap through the same normalized pointer path', () => {
    const onRoll = vi.fn<(launch: DiceRollLaunch) => void>()
    const button = renderButton(onRoll)
    const rect = cast<DOMRect>({
      left: 10,
      top: 10,
      width: 200,
      height: 100,
      right: 210,
      bottom: 110,
      x: 10,
      y: 10,
      toJSON: () => ({}),
    })
    vi.spyOn(button, 'getBoundingClientRect').mockReturnValue(rect)

    fireEvent.click(button, { clientX: 110, clientY: 85, detail: 1 })

    expect(onRoll).toHaveBeenCalledTimes(1)
    const launch = onRoll.mock.calls[0]?.[0]
    expect(launch?.pointerX).toBeCloseTo(0.5)
    expect(launch?.pointerY).toBeCloseTo(0.75)
  })

  it('uses neutral coordinates and fresh entropy for keyboard and assistive activation', () => {
    const onRoll = vi.fn<(launch: DiceRollLaunch) => void>()
    const button = renderButton(onRoll)

    fireEvent.keyDown(button, { key: 'Enter' })
    fireEvent.keyDown(button, { key: ' ' })
    fireEvent.click(button, { detail: 0 })

    expect(onRoll).toHaveBeenCalledTimes(3)
    for (const [launch] of onRoll.mock.calls) {
      expect(launch.pointerX).toBe(0.5)
      expect(launch.pointerY).toBe(0.5)
    }
    expect(new Set(onRoll.mock.calls.map(([launch]) => launch.seed)).size).toBe(3)
  })
})
