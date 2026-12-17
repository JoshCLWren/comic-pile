import { it } from 'vitest'
import { lastSteerDebug, peekTargetVector, advanceDiceThrow, createDiceThrow, SPIN_DURATION_MS, type DiceThrowState } from '../components/diceMotion'

const START = { x: 0.61, y: -0.24, z: 0.18 }
const TARGET = { x: -0.37, y: 1.24, z: 0.52 }
const LAUNCH = { x: 0.45, y: -0.25, seed: 12345 }
function quatFromEuler(e: any): any {
  const [x, y, z] = [e.x / 2, e.y / 2, e.z / 2]
  const [a, b, c] = [Math.cos(x), Math.cos(y), Math.cos(z)]
  const [d, f, g] = [Math.sin(x), Math.sin(y), Math.sin(z)]
  return [d * b * c + a * f * g, a * f * c - d * b * g, a * b * g + d * f * c, a * b * c - d * f * g]
}

it('debug', () => {
  let state: DiceThrowState | null = null
  const tq = quatFromEuler(TARGET)
  for (let now = 0; now <= SPIN_DURATION_MS + 64; now += 16) {
    if (!state) state = createDiceThrow(START, LAUNCH)
    const frame = advanceDiceThrow(state, 16, now, now >= 32 ? TARGET : null)
    state = frame.state
    if (now >= 640 && (now % 32 === 0 || frame.settled)) {
      const q = state.quaternion as any
      const v = peekTargetVector(q, tq) as any
      const o = state.omega as any
      console.log({
        now,
        travelled: (state as any).travelled.toFixed(3),
        v: v.map((n: number) => n.toFixed(4)),
        omega: o.map((n: number) => n.toFixed(5)),
        remaining: Math.hypot(...v).toFixed(4),
        settled: frame.settled,
        lastSteerDebug,
        qAfter: q.map((n: number) => Number(n.toFixed(4))),
        tqDebug: tq.map((n: number) => Number(n.toFixed(4))),
      })
    }
    if (frame.settled) break
  }
})
