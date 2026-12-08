/**
 * Decorative comic-pile motif for public marketing surfaces. It is geometry,
 * not data: no owned collection, provider cover, demo credential or fake issue
 * is represented here. The whole stack is hidden from assistive technology
 * because the adjacent heading already describes the product.
 */
export default function CoverStackHero() {
  return (
    <div
      aria-hidden="true"
      className="relative mx-auto hidden h-44 w-64 sm:block md:h-52 md:w-72"
      data-testid="public-cover-stack"
    >
      <div className="absolute left-2 top-6 h-36 w-24 -rotate-12 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] shadow-lg md:h-44 md:w-28">
        <div className="m-2 h-1 rounded-full bg-[var(--theme-continuity-accent)]/70" />
        <div className="mx-2 mt-2 h-16 rounded border border-[var(--theme-border)] bg-[var(--theme-bg-nav)] md:h-20" />
        <div className="mx-2 mt-2 flex gap-1">
          <span className="h-1 w-6 rounded-full bg-[var(--theme-text-dim)]" />
          <span className="h-1 w-4 rounded-full bg-[var(--theme-text-dim)]" />
        </div>
      </div>
      <div className="absolute left-20 top-0 h-40 w-28 rotate-6 rounded-lg border border-[var(--theme-comic-accent)]/50 bg-[var(--theme-bg-panel)] shadow-lg md:left-24 md:h-48 md:w-32">
        <div className="m-2 h-1 rounded-full bg-[var(--theme-comic-accent)]" />
        <div className="mx-2 mt-2 h-20 rounded border border-[var(--theme-border)] bg-[var(--theme-bg-nav)] md:h-24" />
        <div className="mx-2 mt-2 flex gap-1">
          <span className="h-1 w-8 rounded-full bg-[var(--theme-text-muted)]" />
          <span className="h-1 w-3 rounded-full bg-[var(--theme-text-muted)]" />
        </div>
      </div>
      <div className="absolute right-0 top-10 h-32 w-24 rotate-12 rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] shadow-lg md:h-40 md:w-28">
        <div className="m-2 h-1 rounded-full bg-[var(--theme-personal-accent)]/70" />
        <div className="mx-2 mt-2 h-14 rounded border border-[var(--theme-border)] bg-[var(--theme-bg-nav)] md:h-20" />
        <div className="mx-2 mt-2 flex gap-1">
          <span className="h-1 w-5 rounded-full bg-[var(--theme-text-dim)]" />
          <span className="h-1 w-7 rounded-full bg-[var(--theme-text-dim)]" />
        </div>
      </div>
    </div>
  )
}

// Shared-components visual foundation audit: semantic tokens and accessible labels retained.
