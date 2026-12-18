import type { ReadingListMode } from '../../services/api-custom-cbl'

/**
 * #7229: the reader-owned preferred default for future new Reading Lists.
 *
 * The parent owns persistence through the preferences endpoint; this control
 * only presents the effective default and reports an explicit choice. The
 * select reuses the established reading-list form control styling.
 */
export function PreferredDefaultListMode({
  value,
  onChange,
}: {
  value: ReadingListMode
  onChange: (next: ReadingListMode) => void
}) {
  return (
    <label className="block text-sm font-medium text-[var(--theme-text-primary)]">
      Default for new lists
      <select
        aria-label="Default for new lists"
        value={value}
        onChange={(event) => {
          const next = event.target.value
          if (next === 'strict' || next === 'loose' || next === 'unordered') onChange(next)
        }}
        className="mt-1 min-h-11 w-full rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm text-[var(--theme-text-primary)]"
      >
        <option value="strict">Strict</option>
        <option value="loose">Loose</option>
        <option value="unordered">Any order</option>
      </select>
      <span className="mt-1 block text-xs font-normal text-[var(--theme-text-muted)]">Lists you create or adopt start in this order. Existing lists keep their own mode.</span>
    </label>
  )
}
