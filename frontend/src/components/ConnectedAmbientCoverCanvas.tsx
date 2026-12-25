import { FreezeAmbientFade } from '../hooks/useAmbientRotation'
import { memo } from 'react'
import AmbientCoverCanvas, { planAmbientGrid, type AmbientCoverCanvasProps } from './AmbientCoverCanvas'
import { useCanvasSize } from '../hooks/useCanvasSize'
import { useAmbientCovers, type AmbientControls } from '../hooks/useAmbientCovers'

export type ConnectedAmbientCoverCanvasProps = AmbientControls & Pick<AmbientCoverCanvasProps, 'width' | 'height' | 'className'>

// While paused, freeze both the measured grid and its data. In particular,
// a late page response must not mount another batch of image requests.
const Wall = memo(
  function Wall({ active, ...props }: AmbientCoverCanvasProps & { active: boolean }) {
    return active ? <AmbientCoverCanvas {...props} /> : null
  },
  (_previous, next) => !next.active,
)

function ReaderCanvas({ width, height, className, ...controls }: ConnectedAmbientCoverCanvasProps) {
  const size = useCanvasSize(width, height)
  const count = planAmbientGrid(size.width, size.height)?.tileCount ?? 0
  const { active, rotating, covers, onCoverError } = useAmbientCovers(count, controls)
  return (
    <div ref={size.rootRef} aria-hidden="true" className={`absolute inset-0 pointer-events-none overflow-hidden ${className ?? ''}`}>
      <FreezeAmbientFade.Provider value={!active ? 'paused' : rotating ? 'playing' : 'still'}>
        <Wall active={active} width={size.width} height={size.height} covers={covers} onCoverError={onCoverError} />
      </FreezeAmbientFade.Provider>
    </div>
  )
}

/** Mount inside a positioned page, behind the foreground. Reader changes
 * discard painted images, broken URLs and in-progress decode callbacks. */
export default function ConnectedAmbientCoverCanvas(props: ConnectedAmbientCoverCanvasProps) {
  if (props.enabled === false || !(props.ownerId > 0)) return null
  return <ReaderCanvas key={props.ownerId} {...props} />
}
