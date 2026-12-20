import { fireEvent, render } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { DiceLaunchContext } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

// The rendered die's throw motion is covered by the shared regression suite
// registered from Dice3D.test.tsx (testUtils/dice3dThrowMotionRegression.tsx),
// which observes the same Three.js double as the component suite; this file
// therefore exercises the launch-capture input side without a module double.

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

describe('RollDiceButton launch capture (#7234)', () => {
  it('captures normalized local click coordinates and mixes fresh entropy per activation', () => {
    // SAFETY: the stub supplies the DOMRect fields localActivationCoordinates
    // reads (left/top/width/height); jsdom returns a zero rect otherwise.
    const rect = { left: 100, top: 50, width: 200, height: 100 } as DOMRect
    vi.spyOn(HTMLButtonElement.prototype, 'getBoundingClientRect').mockReturnValue(rect)
    const entropy = vi.spyOn(Math, 'random')
      .mockReturnValueOnce(0.1)
      .mockReturnValueOnce(0.9)
    const onRoll = vi.fn<(launch: DiceLaunchContext) => void>()
    const { getByTestId } = render(
      <RollDiceButton sides={6} value={1} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    const button = getByTestId('main-die-3d')
    fireEvent.click(button, { clientX: 250, clientY: 100 })
    fireEvent.click(button, { clientX: 250, clientY: 100 })
    expect(onRoll).toHaveBeenCalledTimes(2)
    const first = onRoll.mock.calls[0][0]
    const second = onRoll.mock.calls[1][0]
    expect(first).toMatchObject({ x: 0.5, y: 0 })
    expect(second).toMatchObject({ x: 0.5, y: 0 })
    expect(first.seed).not.toBe(second.seed)
    expect(entropy).toHaveBeenCalledTimes(2)
  })

  it('uses neutral coordinates with fresh entropy for keyboard activation', () => {
    const entropy = vi.spyOn(Math, 'random')
      .mockReturnValueOnce(0.2)
      .mockReturnValueOnce(0.8)
    const onRoll = vi.fn<(launch: DiceLaunchContext) => void>()
    const { getByTestId } = render(
      <RollDiceButton sides={6} value={1} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    const button = getByTestId('main-die-3d')
    fireEvent.keyDown(button, { key: 'Enter' })
    fireEvent.keyDown(button, { key: ' ' })
    expect(onRoll).toHaveBeenCalledTimes(2)
    const first = onRoll.mock.calls[0][0]
    const second = onRoll.mock.calls[1][0]
    expect(first).toMatchObject({ x: 0, y: 0 })
    expect(second).toMatchObject({ x: 0, y: 0 })
    expect(first.seed).not.toBe(second.seed)
    expect(entropy).toHaveBeenCalledTimes(2)
  })

  it('captures touch coordinates when the synthesized click has no point', () => {
    // SAFETY: the stub supplies the DOMRect fields localActivationCoordinates
    // reads (left/top/width/height); jsdom returns a zero rect otherwise.
    const rect = { left: 0, top: 0, width: 100, height: 100 } as DOMRect
    vi.spyOn(HTMLButtonElement.prototype, 'getBoundingClientRect').mockReturnValue(rect)
    const onRoll = vi.fn()
    const { getByTestId } = render(
      <RollDiceButton sides={6} value={1} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    const button = getByTestId('main-die-3d')
    fireEvent.touchStart(button, { touches: [{ clientX: 75, clientY: 25 }] })
    fireEvent.click(button)
    expect(onRoll).toHaveBeenCalledTimes(1)
    expect(onRoll.mock.calls[0][0]).toMatchObject({ x: 0.5, y: -0.5 })
  })
})