import type { KeyboardEvent } from 'react'

export interface ChoiceOption<T extends string> {
  value: T
  label: string
}

/**
 * Shared radiogroup for independent appearance choices: arrows move and
 * select, Home/End jump, and focus follows the checked option.
 */
export default function AppearanceChoices<T extends string>({
  labelId,
  options,
  selected,
  optionRefs,
  onSelect,
}: {
  labelId: string
  options: ReadonlyArray<ChoiceOption<T>>
  selected: T
  optionRefs: { current: Array<HTMLButtonElement | null> }
  onSelect: (value: T) => void
}) {
  const handleKeyDown = (index: number) => (event: KeyboardEvent<HTMLButtonElement>) => {
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight' || event.key === 'ArrowDown') {
      nextIndex = (index + 1) % options.length
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowUp') {
      nextIndex = (index - 1 + options.length) % options.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = options.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    onSelect(options[nextIndex].value)
    optionRefs.current[nextIndex]?.focus()
  }

  return (
    <div role="radiogroup" aria-labelledby={labelId} className="mt-3 flex flex-wrap gap-2">
      {options.map((option, index) => {
        const isSelected = selected === option.value
        return (
          <button
            key={option.value}
            ref={(element) => {
              optionRefs.current[index] = element
            }}
            type="button"
            role="radio"
            aria-checked={isSelected}
            tabIndex={isSelected ? 0 : -1}
            onClick={() => onSelect(option.value)}
            onKeyDown={handleKeyDown(index)}
            className={
              isSelected
                ? 'min-h-11 rounded-xl border border-transparent bg-[var(--theme-primary-action)] px-4 text-sm font-medium text-[var(--theme-primary-action-text)] transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
                : 'min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-4 text-sm font-medium text-[var(--theme-text-primary)] transition-colors hover:bg-[var(--theme-bg-hover)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'
            }
          >
            {option.label}
          </button>
        )
      })}
    </div>
  )
}
