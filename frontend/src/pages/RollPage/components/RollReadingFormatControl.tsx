import { useEffect, useState } from 'react'
import type { RollTagFilterDraft } from '../../../hooks/useRollTagFilters'
import { formatOf, withFormat, type ReadingFormat } from '../rollReadingFormat'

const FORMAT_LABELS: Record<ReadingFormat, string> = { all: 'All', physical: 'Physical', digital: 'Digital' }

const segmentClass = (active: boolean) =>
  `min-h-11 rounded-lg border px-3 text-xs font-semibold transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-[var(--theme-focus-ring)] disabled:opacity-50 ${
    active
      ? 'border-[var(--theme-primary-action)] bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)]'
      : 'border-[var(--theme-border)] text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)]'
  }`

interface Props {
  /** The reader's private `physical` tag id. */
  physicalId: number
  /** The filters the choice applies to: the open draft, or the saved filters. */
  filters: RollTagFilterDraft
  /** True while the tag editor draft is open, so closing it drops a pending prompt. */
  editorOpen: boolean
  disabled: boolean
  onChange: (next: RollTagFilterDraft) => void
}

/**
 * One-click All / Physical / Digital Roll control (#6776) over the existing
 * saved tag filters. It never hardcodes a tag: the parent passes the reader's
 * own `physical` tag id, and unrelated include and exclude tags are kept.
 */
export function RollReadingFormatControl({ physicalId, filters, editorOpen, disabled, onChange }: Props) {
  const [pending, setPending] = useState<{ otherIncludeCount: number } | null>(null)
  const current = formatOf(filters, physicalId)
  // Any filter or editor change invalidates the Match all prompt: confirming it
  // must never apply a snapshot the reader already discarded (Cancel, Reset, Clear).
  const filterKey = `${filters.includeMode}|${[...filters.includeTagIds].sort((a, b) => a - b).join(',')}|${[...filters.excludeTagIds].sort((a, b) => a - b).join(',')}`

  useEffect(() => {
    setPending(null)
  }, [editorOpen, filterKey])

  const choose = (format: ReadingFormat) => {
    const change = withFormat(filters, physicalId, format)
    if (change.kind === 'needs-match-all') {
      setPending({ otherIncludeCount: change.otherIncludeCount })
      return
    }
    setPending(null)
    onChange(change.draft)
  }

  const confirmMatchAll = () => {
    setPending(null)
    const change = withFormat({ ...filters, includeMode: 'all' }, physicalId, 'physical')
    if (change.kind === 'apply') onChange(change.draft)
  }

  return (
    <div className="space-y-2">
      <div role="group" aria-label="Reading format" className="flex flex-wrap items-center gap-1">
        <span className="mr-1 text-xs font-semibold text-[var(--theme-text-muted)]">Format</span>
        {(['all', 'physical', 'digital'] as const).map((format) => (
          <button
            key={format}
            type="button"
            aria-pressed={current === format}
            disabled={disabled}
            onClick={() => choose(format)}
            className={segmentClass(current === format)}
          >
            {FORMAT_LABELS[format]}
          </button>
        ))}
      </div>
      {current === 'mixed' && pending === null && (
        <p className="text-xs text-[var(--theme-text-muted)]">
          Physical is one of several Match any tags, so digital comics can still roll.
        </p>
      )}
      {pending !== null && (
        <div role="alert" className="space-y-2 rounded-lg border border-[var(--theme-border)] p-2 text-xs text-[var(--theme-text-primary)]">
          <p>
            Your include tags use Match any. To roll only physical comics, every include tag must match, so{' '}
            {pending.otherIncludeCount === 1 ? 'your other include tag' : `your ${pending.otherIncludeCount} other include tags`}{' '}
            would also be required.
          </p>
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              disabled={disabled}
              onClick={confirmMatchAll}
              className="min-h-11 rounded-xl bg-[var(--theme-primary-action)] px-3 font-semibold text-[var(--theme-primary-action-text)] disabled:opacity-50"
            >
              Use Match all
            </button>
            <button type="button" onClick={() => setPending(null)} className="action-quiet min-h-11 rounded-xl px-3 font-semibold">
              Keep current filters
            </button>
          </div>
        </div>
      )}
    </div>
  )
}
