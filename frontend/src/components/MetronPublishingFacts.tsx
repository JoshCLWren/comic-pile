import type { components } from '../generated/openapi'
import DataSourceCredit, { metronSource } from './DataSourceCredit'

export type MetronIssueFacts = components['schemas']['MetronIssueFactsResponse']

/** Metron stores price as a decimal USD string; show a stable currency readout. */
export function formatMetronPrice(price: string | null | undefined): string | null {
  if (!price) return null
  const amount = Number.parseFloat(price)
  if (!Number.isFinite(amount) || amount < 0) return null
  return new Intl.NumberFormat('en-US', {
    style: 'currency',
    currency: 'USD',
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(amount)
}

export function formatMetronPageCount(pageCount: number | null | undefined): string | null {
  if (pageCount == null || !Number.isInteger(pageCount) || pageCount < 0) return null
  return `${pageCount} ${pageCount === 1 ? 'page' : 'pages'}`
}

/** Render only facts Metron actually has; never leave an empty row or section. */
export function hasMetronPublishingFacts(facts: MetronIssueFacts | null | undefined): boolean {
  if (!facts) return false
  return (
    formatMetronPrice(facts.price) !== null ||
    formatMetronPageCount(facts.page_count) !== null ||
    (facts.barcode?.trim().length ?? 0) > 0 ||
    (Array.isArray(facts.variants) && facts.variants.length > 0) ||
    (Array.isArray(facts.reprints) && facts.reprints.length > 0)
  )
}

interface MetronPublishingFactsProps {
  facts: MetronIssueFacts | null | undefined
}

export default function MetronPublishingFacts({ facts }: MetronPublishingFactsProps) {
  if (!hasMetronPublishingFacts(facts)) return null

  const price = formatMetronPrice(facts?.price)
  const pages = formatMetronPageCount(facts?.page_count)
  const barcode = facts?.barcode?.trim() || null
  const variants = Array.isArray(facts?.variants) ? facts!.variants : []
  const reprints = Array.isArray(facts?.reprints) ? facts!.reprints : []

  return (
    <section
      aria-label="Metron publishing facts"
      data-testid="metron-publishing-facts"
      className="surface-panel space-y-3 rounded-xl p-3"
    >
      <h2 className="text-sm font-semibold text-[var(--theme-text-primary)]">Publishing facts</h2>
      {(price || pages || barcode) && (
        <dl className="grid grid-cols-1 gap-2 md:grid-cols-2">
          {price && (
            <div className="min-w-0">
              <dt className="text-[11px] text-[var(--theme-text-muted)]">Price</dt>
              <dd className="text-xs font-semibold text-[var(--theme-text-primary)]">{price}</dd>
            </div>
          )}
          {pages && (
            <div className="min-w-0">
              <dt className="text-[11px] text-[var(--theme-text-muted)]">Pages</dt>
              <dd className="text-xs font-semibold text-[var(--theme-text-primary)]">{pages}</dd>
            </div>
          )}
          {barcode && (
            <div className="min-w-0">
              <dt className="text-[11px] text-[var(--theme-text-muted)]">Barcode</dt>
              <dd className="break-all text-xs font-semibold text-[var(--theme-text-primary)]">
                {barcode}
              </dd>
            </div>
          )}
        </dl>
      )}
      {variants.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5 text-xs">
          <span className="text-[11px] text-[var(--theme-text-muted)]">Variants</span>
          {variants.map((id) => (
            <span
              key={id}
              className="rounded-lg border border-[var(--theme-border)] px-2 py-0.5 text-[11px] text-[var(--theme-text-primary)]"
            >
              #{id}
            </span>
          ))}
        </div>
      )}
      {reprints.length > 0 && (
        <div className="flex flex-wrap items-center gap-1.5 text-xs">
          <span className="text-[11px] text-[var(--theme-text-muted)]">Reprints</span>
          {reprints.map((id) => (
            <span
              key={id}
              className="rounded-lg border border-[var(--theme-border)] px-2 py-0.5 text-[11px] text-[var(--theme-text-primary)]"
            >
              #{id}
            </span>
          ))}
        </div>
      )}
      <DataSourceCredit sources={[metronSource()]} />
    </section>
  )
}
