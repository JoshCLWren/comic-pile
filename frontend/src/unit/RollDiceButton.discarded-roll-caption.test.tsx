/**
 * Issue #7389: the die button caption must never name a face the die no longer
 * shows. While a roll is on screen the renderer announces the winning face into
 * `previewFace`; Cancel roll / rate / snooze discard that offer and the die
 * returns to its idle showcase. The stale winner must not survive the cleared
 * roll and contradict the visible die and its label.
 */
import { act, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

// Capture the renderer's `onPreviewFace` bridge through the RollDiceButton
// renderer seam, so a test can announce the exact face the 3D die shows,
// including the stale winner left by a discarded roll.
type PreviewBridge = { onPreviewFace: ((face: number | null) => void) | null }
const previewBridge: PreviewBridge = {
  onPreviewFace: null,
}

function StubDie({ onPreviewFace }: { onPreviewFace?: (face: number | null) => void }) {
  previewBridge.onPreviewFace = onPreviewFace ?? null
  return null
}

function faceArt(sides: number): DiceFaceArt[] {
  return Array.from({ length: sides }, (_, index) => ({
    face: index + 1,
    issueId: 100 + index,
    threadId: 900 + index,
    coverUrl: null,
    identityLabel: `Comic ${index + 1} #${index + 1}`,
  }))
}

describe('RollDiceButton caption after a discarded roll (#7389)', () => {
  beforeEach(() => {
    previewBridge.onPreviewFace = null
  })

  it('drops the announced winner when Cancel roll clears the offer', () => {
    const art = faceArt(20)
    const { rerender } = render(
      <RollDiceButton sides={20} value={15} isRolling={false} hasRolled faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )

    // The renderer announces the winning face while the offer is on screen.
    act(() => {
      previewBridge.onPreviewFace?.(15)
    })
    expect(screen.getByTestId('roll-dice-caption')).toHaveTextContent('Face 15 of 20')

    // Cancel roll: the offer is discarded and the die resets to its idle face.
    rerender(
      <RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false} faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )

    const caption = screen.getByTestId('roll-dice-caption')
    expect(caption).not.toHaveTextContent('Face 15 of 20')
    expect(caption).toHaveTextContent('Face 1 of 20')
    expect(caption).toHaveTextContent('Comic 1 #1')
  })

  it('still tracks the live idle preview when no roll was discarded', () => {
    const art = faceArt(20)
    render(
      <RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false} faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )

    act(() => {
      previewBridge.onPreviewFace?.(7)
    })
    expect(screen.getByTestId('roll-dice-caption')).toHaveTextContent('Face 7 of 20')
  })

  it('re-announced idle faces keep working after a discarded roll', () => {
    const art = faceArt(20)
    const { rerender } = render(
      <RollDiceButton sides={20} value={15} isRolling={false} hasRolled faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )
    act(() => {
      previewBridge.onPreviewFace?.(15)
    })

    rerender(
      <RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false} faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )
    // The renderer re-announces the visible idle face after the reset.
    act(() => {
      previewBridge.onPreviewFace?.(3)
    })
    expect(screen.getByTestId('roll-dice-caption')).toHaveTextContent('Face 3 of 20')
  })
})