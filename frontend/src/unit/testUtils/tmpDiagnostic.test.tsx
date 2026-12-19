import { act, render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import Dice3D from '../../components/Dice3D'
import { cast } from '../../utils/cast'
import type { DiceLaunchContext } from '../../components/diceTypes'
import { diceMock } from './dice3dHarness'

vi.mock('three', async () => (await import('./dice3dHarness')).createThreeMock())

vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
  cast<CanvasRenderingContext2D>({
    fillRect: vi.fn(), strokeRect: vi.fn(), fillText: vi.fn(),
  }),
)

const launchA: DiceLaunchContext = { x: 0.2, y: -0.4, seed: 0x12345678 }
const launchB: DiceLaunchContext = { x: -0.7, y: 0.6, seed: 0x87654321 }

describe('diagnostic', () => {
  it('prints per-combination travel', () => {
    const responseAtMs = 120
    const launchAt = 1000
    const rows: string[] = []
    for (const sides of [2, 4, 6, 8, 10, 12, 20] as const) {
      const faces = sides === 2 ? [1, 2] : [1, sides]
      for (const [li, launch] of [launchA, launchB].entries()) {
        for (const face of faces) {
          let nextFrame: FrameRequestCallback | undefined
          vi.stubGlobal('requestAnimationFrame', vi.fn((callback: FrameRequestCallback) => {
            nextFrame = callback
            return 1
          }))
          const onSettled = vi.fn()
          const { rerender, unmount } = render(
            <Dice3D sides={sides} value={1} isRolling launch={launch} onSettled={onSettled} />,
          )
          const tick = (timestamp: number) => act(() => { nextFrame?.(timestamp) })
          const pos = () => diceMock.lastMesh?.position ?? { x: 0, y: 0, z: 0 }
          tick(launchAt)
          tick(launchAt + responseAtMs)
          const before = { ...pos() }
          rerender(
            <Dice3D sides={sides} value={1} isRolling launch={launch} onSettled={onSettled} spin={{ token: face, face }} />,
          )
          tick(launchAt + responseAtMs)
          const positions = [before]
          for (let at = launchAt + responseAtMs + 16; at <= launchAt - 16 + 500 + 16; at += 16) {
            tick(at)
            positions.push({ ...pos() })
            if (onSettled.mock.calls.length > 0) break
          }
          const xs = positions.map((p) => p.x)
          const ys = positions.map((p) => p.y)
          const zs = positions.map((p) => p.z)
          rows.push(
            `d${sides} launch${li} face${face}: x[${Math.min(...xs).toFixed(3)},${Math.max(...xs).toFixed(3)}] `
            + `y[${Math.min(...ys).toFixed(3)},${Math.max(...ys).toFixed(3)}] `
            + `z[${Math.min(...zs).toFixed(3)},${Math.max(...zs).toFixed(3)}]`,
          )
          unmount()
        }
      }
    }
    console.log(rows.join('\n'))
    expect(true).toBe(true)
  })
})
