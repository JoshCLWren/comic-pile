import type { CBLAdoptionPreview } from '../services/api-cbl-sources'
import { CblAdoptionCoverStrip } from './CblAdoptionCoverStrip'

interface CblAdoptionSummaryProps {
  preview: CBLAdoptionPreview
  needsAttentionCount: number
}

/**
 * Compact attention readout and real cover evidence for one reviewed CBL source.
 *
 * The preview status line already owns the single overlap sentence with entries,
 * existing, and new counts; this panel must not repeat those totals.
 */
export function CblAdoptionSummary({ preview, needsAttentionCount }: CblAdoptionSummaryProps) {
  return (
    <div className="space-y-3" data-testid="cbl-adoption-summary">
      <dl className="flex flex-wrap items-baseline gap-x-4 gap-y-1 text-xs">
        <div className="flex items-baseline gap-1">
          <dt className="text-[var(--theme-text-dim)]">Need attention</dt>
          <dd className="font-bold tabular-nums text-[var(--theme-text-primary)]">{needsAttentionCount}</dd>
        </div>
      </dl>
      <CblAdoptionCoverStrip entries={preview.entries} />
    </div>
  )
}
