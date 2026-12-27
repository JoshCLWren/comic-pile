/**
 * Summary skeleton for the Roll result (#7545).
 *
 * Reserves the loaded Summary details' geometry while issue metadata is
 * in flight: the summary row alone where the details start closed
 * (below lg), plus three text-xs leading-relaxed lines (h-5 each) where
 * they start open, so the sections below do not jump when the summary
 * arrives. The heading bar matches the loaded row's tallest line
 * (h-6), and the empty content tray keeps the loaded space-y margin.
 */
export function ComicSummarySkeleton({ isDesktop }: { isDesktop: boolean }) {
  return (
    <div data-testid="comic-summary-skeleton" role="status" aria-live="polite" className="flow-root">
      <span className="sr-only">Loading summary…</span>
      <div aria-hidden="true" className="flex items-center gap-2 p-2">
        <span className="block h-6 w-20 rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
      </div>
      <div aria-hidden="true" className={`mt-2 border-l border-[var(--theme-border)] pl-6 pr-2 ${isDesktop ? 'pb-2' : ''}`}>
        {isDesktop && (
          <>
            <span className="block h-5 w-full rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
            <span className="block h-5 w-11/12 rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
            <span className="block h-5 w-3/5 rounded bg-[var(--theme-bg-hover)] motion-safe:animate-pulse" />
          </>
        )}
      </div>
    </div>
  )
}
