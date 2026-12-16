import { render } from '@testing-library/react'
import { expect, it } from 'vitest'
import Dice3D from '../../components/Dice3D'
import { diceMock } from './dice3dHarness'

export function registerIdleClockRegression(frameDriver: () => { tick: (timestamp: number) => void }) {
  it('advances the same idle pose at low refresh and normal refresh rates (#7233)', () => {
    function poseAt(frameCount: number) {
      const frames = frameDriver()
      const { unmount } = render(<Dice3D sides={2} value={1} />)
      frames.tick(1000)
      const mesh = diceMock.lastMesh
      if (mesh == null) throw new Error('the mounted die must have a mesh')
      const initial = mesh.rotation.x
      for (let frame = 1; frame <= frameCount; frame++) {
        frames.tick(1000 + 2400 * frame / frameCount)
      }
      const angle = mesh.rotation.x
      expect(Math.abs(angle - initial)).toBeGreaterThan(0.5)
      unmount()
      return [Math.sin(angle), Math.cos(angle)]
    }

    const normal = poseAt(144) // 60 Hz
    const slow = poseAt(30) // 12.5 Hz
    expect(slow[0]).toBeCloseTo(normal[0], 6)
    expect(slow[1]).toBeCloseTo(normal[1], 6)
  })
}
