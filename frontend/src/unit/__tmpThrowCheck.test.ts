import { it } from 'vitest'
import {
  createDiceLaunchContext, createThrowLanding, getThrowInitialVelocity,
  getThrowTumbleAngularAcceleration, getThrowTumbleAngularVelocity,
  getThrowTumbleQuaternion, quaternionConjugate, quaternionFromEuler,
  quaternionLog, quaternionMultiply, sampleThrowLandingQuaternion,
} from '../components/diceThrowMotion'

it('checks no reversal and speed shape', () => {
  let worst = 0
  let worstInfo = ''
  for (let s = 0; s < 50; s++) {
    const launch = createDiceLaunchContext((s % 7) / 3 - 1, ((s * 3) % 11) / 5 - 1, (s * 0.137) % 1)
    for (const delay of [0, 16, 80, 240, 600, 1100]) {
      for (const goal of [{x:0,y:0,z:0},{x:0.4,y:1.1,z:-0.3},{x:-2.1,y:0.7,z:2.4}]) {
        const base = quaternionFromEuler({x:0.3,y:-0.2,z:0.1})
        const v = getThrowInitialVelocity(6, launch)
        const start = getThrowTumbleQuaternion(delay, 6, base, launch, v)
        const vel = getThrowTumbleAngularVelocity(delay, 6, base, launch, v)
        const acc = getThrowTumbleAngularAcceleration(delay, 6, base, launch, v)
        const plan = createThrowLanding(start, goal, vel, 1080, 6, launch, acc)
        const len = Math.hypot(plan.totalRotation.x, plan.totalRotation.y, plan.totalRotation.z)
        const axis = {x: plan.totalRotation.x/len, y: plan.totalRotation.y/len, z: plan.totalRotation.z/len}
        let prev = sampleThrowLandingQuaternion(plan, 0)
        for (let i = 1; i <= 100; i++) {
          const q = sampleThrowLandingQuaternion(plan, 1080*i/100)
          const d = quaternionLog(quaternionMultiply(q, quaternionConjugate(prev)))
          const proj = d.x*axis.x + d.y*axis.y + d.z*axis.z
          if (proj < worst) { worst = proj; worstInfo = JSON.stringify({s,delay,goal,proj,acc,vel}) }
          prev = q
        }
      }
    }
  }
  console.log('worst projection', worst, worstInfo)
})
