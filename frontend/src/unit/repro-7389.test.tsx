import { act, render } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import Dice3D from '../components/Dice3D'
import { SPIN_DURATION_MS } from '../components/diceMotion'
import { diceMock, installDice3DHarness, createThreeMock } from './testUtils/dice3dHarness'

vi.mock('three', async () => (await import('./testUtils/dice3dHarness')).createThreeMock())
installDice3DHarness()

function frameDriver() {
  let nextFrame: FrameRequestCallback | undefined
  vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
    nextFrame = callback
    return 1
  }))
  return {
    tick: (timestamp: number) => act(() => { nextFrame?.(timestamp) }),
  }
}

function fixtureArt(sides: number) {
  return Array.from({ length: sides }, (_, index) => ({
    face: index + 1,
    issueId: 100 + index,
    threadId: 900 + index,
    coverUrl: null,
    identityLabel: `Fixture ${index + 1}`,
  }))
}

it('repro: observes preview face across roll settle and cancel', () => {
  const frames = frameDriver()
  const onPreviewFace = vi.fn<(face: number | null) => void>()
  const onSettled = vi.fn()
  const sides = 20
  const winnerFace = 15

  const { container, rerender, unmount } = render(
    <Dice3D sides={sides} value={1} faceArt={fixtureArt(sides)} onPreviewFace={onPreviewFace} />,
  )
  const root = container.querySelector('.dice-3d')!

  // Idle a bit.
  for (let at = 1000; at <= 2000; at += 16) frames.tick(at)
  const idlePreview = onPreviewFace.mock.calls.at(-1)?.[0]
  const idleShowcase = root.getAttribute('data-showcase-face')

  // Roll: command a spin to the winner face.
  const token = 999
  rerender(
    <Dice3D
      sides={sides}
      value={winnerFace}
      faceArt={fixtureArt(sides)}
      isRolling
      onSettled={onSettled}
      spin={{ token, face: winnerFace, issueId: 100 + winnerFace - 1, threadId: 900 + winnerFace - 1, identityLabel: `Fixture ${winnerFace}` }}
    />,
  )
  for (let at = 2016; at <= 2000 + SPIN_DURATION_MS + 32; at += 16) frames.tick(at)
  const settledPreview = onPreviewFace.mock.calls.at(-1)?.[0]
  const settledMotion = root.getAttribute('data-motion')
  const settledShowcase = root.getAttribute('data-showcase-face')

  // Cancel: clear spin, roll result resets to 1.
  rerender(<Dice3D sides={sides} value={1} faceArt={fixtureArt(sides)} onPreviewFace={onPreviewFace} />)
  const afterCancelCalls = onPreviewFace.mock.calls.length
  for (let at = 3000; at <= 6000; at += 16) frames.tick(at)
  const finalPreview = onPreviewFace.mock.calls.at(-1)?.[0]
  const finalMotion = root.getAttribute('data-motion')
  const finalShowcase = root.getAttribute('data-showcase-face')
  const mesh = diceMock.lastMesh

  const report = {
    idlePreview,
    idleShowcase,
    settledPreview,
    settledMotion,
    settledShowcase,
    onSettledCalls: onSettled.mock.calls,
    afterCancelCalls,
    finalPreview,
    finalMotion,
    finalShowcase,
    finalRotation: mesh ? { x: mesh.rotation.x, y: mesh.rotation.y, z: mesh.rotation.z } : null,
    previewCallsAfterCancel: onPreviewFace.mock.calls.slice(afterCancelCalls).map((c) => c[0]),
  }
  // Force a visible report through the assertion message.
  expect(report).toEqual('SHOW_ME_THE_REPORT')
  unmount()
})