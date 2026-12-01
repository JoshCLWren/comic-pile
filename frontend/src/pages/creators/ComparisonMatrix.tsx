import type { CreatorComparisonItem } from '../../types'

type MetricRow = {
  label: string
  value: (item: CreatorComparisonItem) => string
}

/** Only real personal values from the scoped comparison projection. */
const METRIC_ROWS: ReadonlyArray<MetricRow> = [
  { label: 'Your average', value: (item) => item.average_rating?.toFixed(1) ?? '—' },
  { label: 'Median', value: (item) => item.median_rating?.toFixed(1) ?? '—' },
  { label: 'Rated issues', value: (item) => String(item.ratings_count) },
  { label: '5★ rate', value: (item) => item.top_rating_rate != null ? `${(item.top_rating_rate * 100).toFixed(1)}% of rated issues` : '—' },
  { label: 'Unread in your library', value: (item) => String(item.unread_upcoming_count) },
  { label: 'Read, no stored rating', value: (item) => String(item.read_unrated_count) },
]

/**
 * Aligned, accessible metric matrix for the URL-selected creators.
 *
 * The table is the comparison's at-a-glance view; the detailed cards below
 * keep the evidence drilldowns. It scrolls only inside its own bounded panel
 * on narrow viewports, never letting the page itself overflow.
 */
export default function ComparisonMatrix({ items }: { items: CreatorComparisonItem[] }) {
  if (items.length < 2) return null
  return (
    <section aria-label="Creator metric comparison" className="surface-panel mt-6 rounded-xl border" style={{ borderColor: 'var(--theme-border)' }}>
      <div className="overflow-x-auto">
        <table className="w-full min-w-max border-collapse text-sm">
          <caption className="sr-only">
            Your personal metrics side by side. These are your own ratings, not public reputation.
          </caption>
          <thead>
            <tr className="border-b border-[var(--theme-border)]">
              <th scope="col" className="px-3 py-2 text-left text-xs font-semibold text-[var(--theme-text-muted)] md:px-4">
                Metric
              </th>
              {items.map((item) => (
                <th
                  key={item.canonical_creator_key}
                  scope="col"
                  className="min-w-28 px-3 py-2 text-left font-bold text-[var(--theme-text-primary)] md:px-4"
                >
                  {item.display_name}
                </th>
              ))}
            </tr>
          </thead>
          <tbody className="divide-y divide-[var(--theme-border)]">
            {METRIC_ROWS.map((row) => (
              <tr key={row.label}>
                <th scope="row" className="px-3 py-2 text-left text-xs font-semibold text-[var(--theme-text-muted)] md:px-4">
                  {row.label}
                </th>
                {items.map((item) => (
                  <td key={item.canonical_creator_key} className="px-3 py-2 font-semibold text-[var(--theme-text-primary)] md:px-4">
                    {row.value(item)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="border-t border-[var(--theme-border)] px-3 py-2 text-xs text-[var(--theme-text-muted)] md:px-4">
        Personal ratings from your own reading history — not public scores. A dash means no
        real value is available yet.
      </p>
    </section>
  )
}
