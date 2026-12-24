import { createContext, useCallback, useContext, useLayoutEffect, useMemo, useState, type ReactNode } from 'react'
import type { AmbientCoverReference } from '../components/ambientCoverPlan'
import ConnectedAmbientCoverCanvas from '../components/ConnectedAmbientCoverCanvas'
import CreatorExhibitCanvas from '../components/CreatorExhibitCanvas'

/** One creator's artwork for the shell wall. */
export interface CreatorWallArt {
  /** Identity of the scene: the same key keeps its decoded tiles mounted. */
  key: string
  covers: AmbientCoverReference[]
  onCoverError: (src: string) => void
}

export interface CreatorWallScene {
  /** Painted instead of the reader's own cover pool. */
  art: CreatorWallArt | null
  /** Decoding out of sight; it never paints before it becomes `art`. */
  next: (CreatorWallArt & { onReady: () => void }) | null
}

interface AmbientWallValue {
  /** Whether this surface has a shared cover wall that can be paused. */
  available: boolean
  paused: boolean
  togglePaused: () => void
}

interface AmbientWallStage {
  setScene: (scene: CreatorWallScene | null) => void
  setHeld: (held: boolean) => void
}

const AmbientWallContext = createContext<AmbientWallValue>({
  available: false,
  paused: false,
  togglePaused: () => undefined,
})

const AmbientWallStageContext = createContext<AmbientWallStage>({
  setScene: () => undefined,
  setHeld: () => undefined,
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
 *
 * A page never paints a wall of its own (#8014). Roll hands its creator's
 * covers to this one through {@link useCreatorWall}; they replace the reader's
 * pool until the creator is cleared or the page is left.
 */
export function AmbientWallProvider({ ownerId, children }: { ownerId: number; children: ReactNode }) {
  const [wall, setWall] = useState({ ownerId, paused: false })
  const [scene, setScene] = useState<CreatorWallScene | null>(null)
  const [held, setHeld] = useState(false)
  // A different reader starts unpaused and with their own covers; adjust during
  // render instead of carrying one account's wall into the next.
  if (wall.ownerId !== ownerId) {
    setWall({ ownerId, paused: false })
    setScene(null)
  }
  const togglePaused = useCallback(() => {
    setWall(value => ({ ...value, paused: !value.paused }))
  }, [])
  const available = ownerId > 0
  const value = useMemo(
    () => ({ available, paused: wall.paused, togglePaused }),
    [available, wall.paused, togglePaused],
  )
  const stage = useMemo(() => ({ setScene, setHeld }), [])

  return (
    <AmbientWallContext.Provider value={value}>
      {available ? (
        <div
          aria-hidden="true"
          data-testid="app-cover-wall"
          className="app-cover-wall pointer-events-none fixed inset-x-0 top-0 -z-10 h-dvh w-full overflow-hidden"
        >
          {scene?.art ? null : (
            <ConnectedAmbientCoverCanvas ownerId={ownerId} paused={wall.paused} suspended={held} />
          )}
          {/* One keyed list: a decoded scene is promoted in place, never remounted. */}
          {[scene?.art, scene?.next].map(art => art ? (
            <CreatorExhibitCanvas
              key={art.key}
              covers={art.covers}
              onCoverError={art.onCoverError}
              {...(art === scene?.next && {
                onReady: scene.next.onReady,
                testId: 'creator-exhibit-staging',
                tileTestId: 'creator-exhibit-staging-tile',
                className: 'creator-exhibit-staging',
              })}
            />
          ) : null)}
        </div>
      ) : null}
      <AmbientWallStageContext.Provider value={stage}>{children}</AmbientWallStageContext.Provider>
    </AmbientWallContext.Provider>
  )
}

// eslint-disable-next-line react-refresh/only-export-components
export function useAmbientWall(): AmbientWallValue {
  return useContext(AmbientWallContext)
}

/**
 * Replace the shell wall's artwork while the caller is mounted. A layout effect
 * keeps the art and the caller's own credit in the same painted frame.
 */
// eslint-disable-next-line react-refresh/only-export-components
export function useCreatorWall(scene: CreatorWallScene | null): void {
  const { setScene } = useContext(AmbientWallStageContext)
  useLayoutEffect(() => setScene(scene), [scene, setScene])
  useLayoutEffect(() => () => setScene(null), [setScene])
}

/** Freeze the shell wall as painted, for example while a die is in the air. */
// eslint-disable-next-line react-refresh/only-export-components
export function useHeldWall(held: boolean): void {
  const { setHeld } = useContext(AmbientWallStageContext)
  useLayoutEffect(() => {
    setHeld(held)
    return () => setHeld(false)
  }, [held, setHeld])
}
