import { it } from 'vitest'
import {
  createDiceLaunchContext, createThrowLanding, getThrowInitialVelocity,
  getThrowTumbleAngularAcceleration, getThrowTumbleAngularVelocity,
  getThrowTumbleQuaternion, quaternionAngleBetween, quaternionFromEuler,
  sampleThrowLandingQuaternion,
} from '../components/diceThrowMotion'

it('debug distance', () => {
  const s=21
  const launch = createDiceLaunchContext((s % 7) / 3 - 1, ((s * 3) % 11) / 5 - 1, (s * 0.137) % 1)
  const delay=1100
  const goal={x:-2.1,y:0.7,z:2.4}
  const base = quaternionFromEuler({x:0.3,y:-0.2,z:0.1})
  const v = getThrowInitialVelocity(6, launch)
  const start = getThrowTumbleQuaternion(delay, 6, base, launch, v)
  const vel = getThrowTumbleAngularVelocity(delay, 6, base, launch, v)
  const acc = getThrowTumbleAngularAcceleration(delay, 6, base, launch, v)
  const plan = createThrowLanding(start, goal, vel, 1080, 6, launch, acc)
  const goalQ = quaternionFromEuler(goal)
  let prevDist = quaternionAngleBetween(sampleThrowLandingQuaternion(plan,0), goalQ)
  let maxIncrease=0, at=0
  for (let i=1;i<=100;i++){
    const q=sampleThrowLandingQuaternion(plan,1080*i/100)
    const dist=quaternionAngleBetween(q,goalQ)
    if (dist>prevDist+1e-9){ if(dist-prevDist>maxIncrease){maxIncrease=dist-prevDist;at=i} }
    prevDist=dist
  }
  console.log({maxIncrease,at,startDist:quaternionAngleBetween(plan.start,goalQ)})
})
