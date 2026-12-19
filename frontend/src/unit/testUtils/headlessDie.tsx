import Dice3D from '../../components/Dice3D'
import { browserDiceResources } from '../../components/diceSceneResources'
import type { Dice3DProps } from '../../components/diceTypes'

const resources = {
  ...browserDiceResources,
  renderer: () => ({
    domElement: document.createElement('canvas'),
    setSize() {}, setPixelRatio() {}, setViewport() {}, setScissor() {},
    setClearColor() {}, render() {}, dispose() {},
  }),
}

// Only GPU drawing is omitted. Camera, topology, projection and face registration are real.
export default function HeadlessDie(props: Dice3DProps) {
  return <Dice3D {...props} resources={resources} />
}
