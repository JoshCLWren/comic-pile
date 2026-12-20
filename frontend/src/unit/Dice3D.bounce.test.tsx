import { describe, expect, it } from 'vitest'
import { quaternionAngleBetween, quaternionFromEuler } from '../components/diceThrowMotion'
import { THROW_CONTACT_PROGRESS } from '../components/diceThrowSpatial'
import type { DiceSide } from '../components/diceTypes'
import { expectedFaceRotation, installDice3DHarness } from './testUtils/dice3dHarness'
import { FRAME_MS, traceBounce, turnBetween, type BounceFrame, type BounceTrace } from './testUtils/dice3dBounceTrace'

installDice3DHarness()

const LAUNCHES = [
  { x: 0.2, y: -0.4, seed: 0x12345678 },
  { x: -0.7, y: 0.6, seed: 0x87654321 },
]
const SIDES: DiceSide[] = [2, 6, 20]
// A prompt answer, a mid answer and a late answer after the 500 ms budget.
const RESPONSES = [120, 300, 700]
const VIEW_EDGE = 0.98

/** Average turn per millisecond over the frames between two clock times. */
function turnRate(frames: BounceFrame[], from: number, to: number): number {
  const window = frames.filter((frame) => frame.at >= from && frame.at <= to)
  let turned = 0
  for (let i = 1; i < window.length; i++) turned += turnBetween(window[i - 1], window[i])
  return turned / Math.max(1, window[window.length - 1].at - window[0].at)
}

/** Phase points of one throw, read from the rendered frames. */
function readPhases(trace: BounceTrace) {
  const rest = trace.frames[0]
  const restHeight = rest.top - rest.bottom
  const landing = trace.frames.slice(trace.landingStart)
  const settled = landing.length - 1
  const duration = landing[settled].at - landing[0].at
  const scheduledContact = landing[0].at + THROW_CONTACT_PROGRESS * duration
  let contact = 0
  landing.forEach((frame, index) => { if (frame.center < landing[contact].center) contact = index })
  let apex = contact
  for (let i = contact; i < landing.length; i++) if (landing[i].center > landing[apex].center) apex = i
  const travel = Math.max(...trace.frames.slice(0, trace.landingStart + contact).map((frame) => (
    Math.hypot(frame.position.x, frame.position.y, frame.position.z))))
  return { rest, restHeight, landing, settled, duration, scheduledContact, contact, apex, travel }
}

describe('Dice3D throw bounce (#7414)', () => {
  for (const sides of SIDES) {
    for (const responseAt of RESPONSES) {
      for (const launch of LAUNCHES) {
        it(`d${sides} answered at ${responseAt} ms leaves, strikes, rebounds and settles on the face (seed ${launch.seed.toString(16)})`, () => {
          const trace = traceBounce(sides, launch, responseAt, sides)
          const phase = readPhases(trace)
          const { landing, contact, apex, settled } = phase

          // Leave: the die travels away from its rest point before contact.
          expect(phase.travel).toBeGreaterThan(0.01)

          // Contact: the lowest point lands within two frames of the planned strike.
          expect(Math.abs(landing[contact].at - phase.scheduledContact)).toBeLessThanOrEqual(2 * FRAME_MS)
          const strike = (phase.rest.center - landing[contact].center) / phase.restHeight
          expect(strike).toBeGreaterThan(0.03)
          expect(landing[contact].shadowVisible).toBe(true)
          expect(landing[contact].shadowOpacity).toBeGreaterThan(0.5)

          // Rebound: the die lifts clear of the strike before it settles.
          expect(apex).toBeGreaterThan(contact)
          expect(apex).toBeLessThan(settled)
          const rebound = (landing[apex].center - landing[contact].center) / phase.restHeight
          expect(rebound).toBeGreaterThan(0.06)

          // Slowdown: the die turns slower after the strike, and slower again after the rebound.
          const before = turnRate(landing, phase.scheduledContact - 3.5 * FRAME_MS, phase.scheduledContact - 0.25 * FRAME_MS)
          const after = turnRate(landing, phase.scheduledContact + 0.25 * FRAME_MS, phase.scheduledContact + 3.5 * FRAME_MS)
          const tail = turnRate(landing, landing[apex].at, landing[settled].at)
          expect(after).toBeLessThan(before)
          expect(tail).toBeLessThan(0.6 * before)

          // No snap: the last step into the face is the smallest step after the strike.
          const steps = landing.slice(contact + 1).map((frame, i) => turnBetween(landing[contact + i], frame))
          const lastStep = steps[steps.length - 1]
          expect(lastStep).toBeLessThanOrEqual(Math.min(...steps.slice(0, -1)) + 1e-9)
          const lastMove = Math.hypot(
            landing[settled].position.x - landing[settled - 1].position.x,
            landing[settled].position.y - landing[settled - 1].position.y,
            landing[settled].position.z - landing[settled - 1].position.z,
          )
          expect(lastMove).toBeLessThan(0.05)

          // The die stays in the stage on every frame.
          for (const frame of trace.frames) {
            expect(frame.bottom).toBeGreaterThanOrEqual(-VIEW_EDGE - 1e-6)
            expect(frame.top).toBeLessThanOrEqual(VIEW_EDGE + 1e-6)
          }

          // Settle: home position and the exact authoritative face.
          expect(landing[settled].motion).toBe('settled')
          expect(trace.settledWith).toEqual([81, sides])
          expect(landing[settled].position).toEqual({ x: 0, y: 0, z: 0 })
          const face = quaternionFromEuler(expectedFaceRotation(sides, sides))
          expect(quaternionAngleBetween(landing[settled].rotation, face)).toBeLessThan(1e-4)
        })
      }
    }
  }

  it('lands reduced motion on the exact face with no strike or rebound', () => {
    const trace = traceBounce(6, LAUNCHES[0], 300, 4, true)
    // The answer frame is the settle frame: no landing wave and no contact shadow.
    expect(trace.frames.length - 1).toBe(trace.landingStart)
    expect(trace.frames.every((frame) => !frame.shadowVisible)).toBe(true)
    expect(trace.settledWith).toEqual([81, 4])
    const last = trace.frames[trace.frames.length - 1]
    expect(last.motion).toBe('settled')
    expect(last.position).toEqual({ x: 0, y: 0, z: 0 })
    const face = quaternionFromEuler(expectedFaceRotation(4, 6))
    expect(quaternionAngleBetween(last.rotation, face)).toBeLessThan(1e-4)
  })
})
