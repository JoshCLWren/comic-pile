import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react'
import ConnectedAmbientCoverCanvas from '../components/ConnectedAmbientCoverCanvas'

interface AmbientWallValue {
  /** Whether this surface has a shared cover wall that can be paused. */
  available: boolean
  paused: boolean
  togglePaused: () => void
}

const AmbientWallContext = createContext<AmbientWallValue>({
  available: false,
  paused: false,
  togglePaused: () => undefined,
})

/**
 * The one decorative cover wall for the signed-in app (#7799).
 *
 * It is mounted above the route tree, at the lowest layer, pointer-inert and
 * hidden from assistive technology. Keeping it here instead of on each page
 * means navigation neither remounts nor refetches it: the reader's cover pool
 * is requested once and shared by every route. Page controls pause the same
 * wall through {@link useAmbientWall}, so the existing pause behavior survives
 * the move.
 */
export function AmbientWallProvider({ ownerId, children }: { ownerId: number; children: ReactNode }) {
  const [wall, setWall] = useState({ ownerId, paused: false })
  // A different reader starts unpaused; adjust during render instead of
  // carrying one account's pause into the next.
  if (wall.ownerId !== ownerId) setWall({ ownerId, paused: false })
  const togglePaused = useCallback(() => {
    setWall(value => ({ ...value, paused: !value.paused }))
  }, [])
  const available = ownerId > 0
  const value = useMemo(
    () => ({ available, paused: wall.paused, togglePaused }),
    [available, wall.paused, togglePaused],
  )

  return (
    <AmbientWallContext.Provider value={value}>
      {available ? (
        <div
          aria-hidden="true"
          data-testid="app-cover-wall"
          className="app-cover-wall pointer-events-none fixed inset-x-0 top-0 -z-10 h-dvh w-full overflow-hidden"
        >
          <ConnectedAmbientCoverCanvas ownerId={ownerId} paused={wall.paused} />
        </div>
      ) : null}
      {children}
    </AmbientWallContext.Provider>
  )
}

// eslint-disable-next-line react-refresh/only-export-components
export function useAmbientWall(): AmbientWallValue {
  return useContext(AmbientWallContext)
}
