import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import '../services/api'
import ConnectedAmbientCoverCanvas from '../components/ConnectedAmbientCoverCanvas'
import { useState } from 'react'
import AmbientCoverCanvas from '../components/AmbientCoverCanvas'

/**
 * Devtools fixture for the ambient cover canvas (#6865).
 *
 * Served only from fixture builds (BUILD_AMBIENT_CANVAS=1). The spec
 * intercepts `/__ambient-canvas-art/*.svg`, so no network or owner data is
 * involved. `?empty=1` renders the empty-data fallback instead.
 */

const COVER_COUNT = 90
const COVERS = Array.from({ length: COVER_COUNT }, (_, index) => ({
  id: `fixture-${index + 1}`,
  coverUrl: `/__ambient-canvas-art/cover-${index + 1}.svg`,
}))

export default function AmbientCanvasFixture() {
  const [clicks, setClicks] = useState(0)
  const [cache] = useState(() => new QueryClient())
  const connected = new URLSearchParams(window.location.search).has('connected')
  const empty = new URLSearchParams(window.location.search).get('empty') === '1'

  return (
    <main className="relative h-screen w-screen overflow-hidden bg-[var(--theme-bg-page)]">
      {connected ? (
        <QueryClientProvider client={cache}>
          <ConnectedAmbientCoverCanvas ownerId={1} />
        </QueryClientProvider>
      ) : <AmbientCoverCanvas covers={empty ? [] : COVERS} />}
      <div className="pointer-events-none relative flex h-full w-full items-center justify-center p-6">
        <section className="surface-panel pointer-events-auto max-w-sm rounded-2xl px-6 py-5 text-center">
          <h1 className="text-lg font-bold text-[var(--theme-text-primary)]">Ambient cover canvas</h1>
          <p className="mt-1 text-sm text-[var(--theme-text-muted)]">
            Decorative tiled backdrop with foreground content above it.
          </p>
          <button
            type="button"
            data-testid="ambient-fixture-action"
            className="mt-4 inline-flex min-h-11 items-center justify-center rounded-lg bg-[var(--theme-primary-action)] px-4 text-sm font-semibold text-[var(--theme-primary-action-text)]"
            onClick={() => setClicks((count) => count + 1)}
          >
            Foreground action
          </button>
          <output data-testid="ambient-fixture-clicks" className="mt-2 block text-xs text-[var(--theme-text-muted)]">
            {clicks}
          </output>
        </section>
      </div>
    </main>
  )
}
