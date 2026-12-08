export default function CoverStackHero() {
  return (
    <div
      aria-hidden="true"
      className="mx-auto hidden h-44 w-64 sm:block md:h-52 md:w-72"
      data-testid="public-cover-stack"
    >
      {/* Minimal decorative element adhering to Night Shift palette. No borders, no complex stacking. */}
      <div className="h-1 w-4 rounded bg-accent-solid" />
    </div>
  )
}
