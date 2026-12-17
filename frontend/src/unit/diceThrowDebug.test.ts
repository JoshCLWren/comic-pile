import { it } from 'vitest'
import { peekQuatToEuler, advanceDiceThrow, createDiceThrow, SPIN_DURATION_MS, type DiceThrowState } from '../components/diceMotion'
import * as THREE from 'three'

const START = { x: 0.61, y: -0.24, z: 0.18 }
const TARGET = { x: -0.37, y: 1.24, z: 0.52 }
const LAUNCH = { x: 0.45, y: -0.25, seed: 12345 }

it('debug euler extraction', () => {
  let state: DiceThrowState | null = null
  for (let now = 0; now <= SPIN_DURATION_MS + 64; now += 16) {
    if (!state) state = createDiceThrow(START, LAUNCH)
    const frame = advanceDiceThrow(state, 16, now, now >= 32 ? TARGET : null)
    state = frame.state
    if (now >= 992 || frame.settled) {
      const q = new THREE.Quaternion(...(state.quaternion as any))
      const three = new THREE.Euler().setFromQuaternion(q, 'XYZ')
      const mine = peekQuatToEuler(state.quaternion as any)
      const mineQ = new THREE.Quaternion().setFromEuler(new THREE.Euler(mine.x, mine.y, mine.z))
      console.log({
        now,
        threeEuler: [three.x, three.y, three.z].map((n) => n.toFixed(3)),
        mineEuler: [mine.x, mine.y, mine.z].map((n) => n.toFixed(3)),
        extractionError: q.angleTo(mineQ).toFixed(4),
        frameRotation: [frame.rotation.x, frame.rotation.y, frame.rotation.z].map((n) => n.toFixed(3)),
        settled: frame.settled,
        gapToTarget: new THREE.Quaternion().setFromEuler(new THREE.Euler(mine.x, mine.y, mine.z)).angleTo(
          new THREE.Quaternion().setFromEuler(new THREE.Euler(TARGET.x, TARGET.y, TARGET.z)),
        ).toFixed(4),
        targetQ: (() => {
          const e = new THREE.Euler(TARGET.x, TARGET.y, TARGET.z)
          const q = new THREE.Quaternion().setFromEuler(e)
          return q.angleTo(new THREE.Quaternion(...(state.quaternion as any))).toFixed(4)
        })(),
      })
    }
    if (frame.settled) break
  }
})
