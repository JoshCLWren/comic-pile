import { it } from 'vitest'
import { getIdleRotation, hashIdleSeed } from '../components/diceMotion'
it('debug', () => {
  const base = { x: 1.1, y: 0.6, z: -0.2 }
  const seed = hashIdleSeed(`20:${JSON.stringify(Array.from({length:20},(_,i)=>[i+1,100+i,900+i,null,`Fixture ${i+1}`,null]))}`)
  console.log('seed', seed)
  console.log('t0', getIdleRotation(0,20,base,seed))
  console.log('t16', getIdleRotation(16,20,base,seed))
  console.log('t32', getIdleRotation(32,20,base,seed))
})
