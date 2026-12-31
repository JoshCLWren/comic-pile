export function ReaderPickerLink({ targetId, open, disabled, onToggle }: {
  targetId: string; open: boolean; disabled: boolean; onToggle: () => void
}) {
  return (
    <a
      href={`#${targetId}`}
      aria-controls={targetId}
      aria-expanded={open}
      aria-disabled={disabled}
      onClick={(event) => {
        event.preventDefault()
        if (!disabled) onToggle()
      }}
      className="inline-flex min-h-11 items-center text-sm font-bold text-[var(--theme-primary-action)] underline"
    >
      {open ? 'Hide issue picker' : 'Choose another owned issue'}
    </a>
  )
}
