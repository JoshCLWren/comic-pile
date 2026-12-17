import { it } from 'vitest'
import { advanceDiceThrow, createDiceThrow, SPIN_DURATION_MS, type DiceThrowState } from '../components/diceMotion'
import * as THREE from 'three'

const FRAME_MS = 16
const START = { x: 0.61, y: -0.24, z: 0.18 }
const TARGET = { x: -0.37, y: 1.24, z: 0.52 }
const LAUNCH = { x: 0.45, y: -0.25, seed: 12345 }

function sep(a: any, b: any) {
  return new THREE.Quaternion().setFromEuler(new THREE.Euler(a.x, a.y, a.z)).angleTo(
    new THREE.Quaternion().setFromEuler(new THREE.Euler(b.x, b.y, b.z)),
  )
}

it('debug', () => {
  for (const targetAtMs of [32, 320, 720]) {
    let state: DiceThrowState | null = null
    const frames: any[] = []
    const infos: any[] = []
    for (let now = 0; now <= SPIN_DURATION_MS + 64; now += FRAME_MS) {
      if (!state) state = createDiceThrow(START, LAUNCH)
      const frame = advanceDiceThrow(state, FRAME_MS, now, now >= targetAtMs ? TARGET : null)
      state = frame.state
      frames.push(frame.rotation)
      infos.push({
        now,
        omega: Math.hypot(...(frame.state.omega as any)),
        travelled: (frame.state as any).travelled,
        settled: frame.settled,
      })
      if (frame.settled) break
    }
    const steps = frames.slice(1).map((f, i) => sep(frames[i], f))
    const maxIndex = steps.indexOf(Math.max(...steps))
    console.log('TARGET_AT', targetAtMs, 'frames', frames.length)
    console.log('maxStep', Math.max(...steps), 'at index', maxIndex, 'now', infos[maxIndex + 1]?.now)
    console.log('steps', steps.map((s) => s.toFixed(3)).join(' '))
    console.log('nearMax', infos.slice(Math.max(0, maxIndex - 2), maxIndex + 3))
  }
})
