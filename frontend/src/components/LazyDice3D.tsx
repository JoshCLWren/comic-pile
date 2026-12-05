import { lazy, Suspense, type ComponentType } from 'react'
import type { Dice3DProps } from './diceTypes'

const Dice3D = lazy(async () => ({
  // SAFETY: the Dice3D module's default export is the Dice3D React component, matching the ComponentType contract.
  default: (await import('./Dice3D')).default as ComponentType<Dice3DProps>,
}))

/**
 * Lazy-loaded wrapper for the Dice3D component.
 * Shows a pulsing placeholder while the 3D dice component loads.
 *
 */
export default function LazyDice3D(props: Dice3DProps) {
  return (
    <Suspense
      fallback={
        // Transparent placeholder: a filled disc painted a dark shape outside
        // the die silhouette while the chunk loaded (#6045 owner regression).
        <div
          className="flex h-full w-full items-center justify-center"
          data-testid="lazy-dice-fallback"
          aria-hidden="true"
        >
          <span
            className="h-12 w-12 animate-pulse rounded-full border-2 border-dashed border-[var(--theme-border)] motion-reduce:animate-none"
            data-testid="lazy-dice-fallback-ring"
          />
        </div>
      }
    >
      <Dice3D {...props} />
    </Suspense>
  )
}
