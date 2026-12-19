import { act, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Dice3DProps, DiceFaceArt } from '../components/diceTypes'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'

type PreviewBridge = { onPreviewFace: ((face: number | null) => void) | null }
const previewBridge: PreviewBridge = { onPreviewFace: null }

function StubDie({ onPreviewFace }: Pick<Dice3DProps, 'onPreviewFace'>) {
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

function captionText(): string {
  return screen.getByTestId('roll-dice-caption').textContent ?? ''
}

describe('scratch', () => {
  beforeEach(() => { previewBridge.onPreviewFace = null })

  it('scenario A: hasRolled true -> false with presentationFace=15, then stub announces 1', () => {
    const art = faceArt(20)
    const { rerender } = render(
      <RollDiceButton sides={20} value={15} isRolling={false} hasRolled faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )
    act(() => { previewBridge.onPreviewFace?.(15) })
    console.log('A after announce 15:', JSON.stringify(captionText()))
    rerender(
      <RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false} presentationFace={15} faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )
    console.log('A after rerender (post-cancel, presentationFace=15):', JSON.stringify(captionText()))
    act(() => { previewBridge.onPreviewFace?.(1) })
    console.log('A after stub announces 1:', JSON.stringify(captionText()))
    expect(true).toBe(true)
  })

  it('scenario B: hasRolled false throughout, stub announces 15 then 1, presentationFace=15', () => {
    const art = faceArt(20)
    const { rerender } = render(
      <RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false} faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )
    act(() => { previewBridge.onPreviewFace?.(15) })
    console.log('B after announce 15:', JSON.stringify(captionText()))
    rerender(
      <RollDiceButton sides={20} value={1} isRolling={false} hasRolled={false} presentationFace={15} faceArt={art} DieRenderer={StubDie} onRoll={vi.fn()} />,
    )
    console.log('B after rerender with presentationFace=15:', JSON.stringify(captionText()))
    act(() => { previewBridge.onPreviewFace?.(1) })
    console.log('B after stub announces 1:', JSON.stringify(captionText()))
    expect(true).toBe(true)
  })
})
