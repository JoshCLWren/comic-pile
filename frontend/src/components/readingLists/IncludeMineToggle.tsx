/** Discover's opt-in for the caller's followed or authored Reading Lists (#7355). */
export function IncludeMineToggle({ checked, disabled, onChange }: {
  checked: boolean
  disabled?: boolean
  onChange: (checked: boolean) => void
}) {
  return <label className="flex min-h-11 items-center gap-2 text-sm font-bold text-[var(--theme-text-primary)]">
    <input
      type="checkbox"
      checked={checked}
      disabled={disabled}
      onChange={(event) => onChange(event.target.checked)}
      className="h-4 w-4 accent-[var(--theme-continuity-accent)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
    />
    Include my lists
  </label>
}
