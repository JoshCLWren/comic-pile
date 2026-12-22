import { useRef, type CSSProperties } from 'react'
import { StarIcon as OutlineStar } from '@heroicons/react/24/outline'
import { StarIcon as SolidStar } from '@heroicons/react/24/solid'

export function ComicIssueRatingSlider({
  value,
  onChange,
  disabled = false,
  inputId = 'comic-issue-rating-input',
  valueId = 'comic-issue-rating-value',
  describedBy,
  showScaleNote = true,
  showValue = true,
  phoneStars = false,
  emptyStartValue = 3,
  likedThreshold,
}: {
  /** Null means the reader has not picked a rating yet. */
  value: number | null
  onChange: (value: string) => void
  disabled?: boolean
  inputId?: string
  valueId?: string
  /** Overrides the default "value" description for hosts with richer context. */
  describedBy?: string
  showScaleNote?: boolean
  /** Hosts that render their own big rating readout set this to false. */
  showValue?: boolean
  phoneStars?: boolean
  /**
   * Keyboard seed while nothing is picked. The range input needs a real
   * position, so the first arrow key starts here (Roll passes its liked line).
   */
  emptyStartValue?: number
  /** Draws the reader's liked line on the scale when the host shows it. */
  likedThreshold?: number
}) {
  const inputRef = useRef<HTMLInputElement>(null)
  const pressedWhileEmpty = useRef(false)
  const isEmpty = value === null
  const sliderValue = value ?? emptyStartValue
  const fillPct = isEmpty ? 0 : Math.min(100, Math.max(0, ((sliderValue - 0.5) / (5.0 - 0.5)) * 100))
  const resolvedDescribedBy = describedBy ?? (showValue ? valueId : undefined)
  return (
    <div className={`min-w-0 flex-1 space-y-1 ${phoneStars ? 'relative' : ''}`}>
      {showValue && (
        <p className="text-3xl font-black leading-none text-[var(--theme-personal-accent)]" id={valueId}>
          {isEmpty ? '–' : sliderValue.toFixed(1)}
        </p>
      )}
      <input
        ref={inputRef}
        type="range"
        id={inputId}
        name="rating"
        min="0.5"
        max="5.0"
        step="0.5"
        value={sliderValue}
        disabled={disabled}
        data-empty={isEmpty ? 'true' : undefined}
        aria-valuetext={isEmpty ? 'No rating yet' : undefined}
        className={`rating-slider h-4 w-full disabled:opacity-50 ${phoneStars ? 'peer max-md:pointer-events-none max-md:absolute max-md:inset-0 max-md:h-full max-md:opacity-0' : ''}`}
        // SAFETY: the custom property is read by the slider fill gradient, not by React's CSSProperties
        style={{ '--slider-fill': `${fillPct}%` } as CSSProperties}
        aria-label="Rating from 0.5 to 5.0 in steps of 0.5"
        aria-describedby={resolvedDescribedBy}
        onPointerDown={(event) => {
          pressedWhileEmpty.current = isEmpty && !disabled && event.button === 0
        }}
        onPointerCancel={() => { pressedWhileEmpty.current = false }}
        onClick={(event) => {
          const startedEmpty = pressedWhileEmpty.current
          pressedWhileEmpty.current = false
          // Native changes win. A click on the resting thumb produces no change
          // event, so explicitly pick its value if this pointer click is still empty.
          if (startedEmpty && isEmpty && !disabled && event.detail > 0) onChange(event.currentTarget.value)
        }}
        onChange={(event) => onChange(event.target.value)}
      />
      {isEmpty && (
        <p className="text-[11px] font-bold text-[var(--theme-text-dim)]" data-testid="rating-empty-prompt">
          Tap to rate
        </p>
      )}
      {phoneStars && (
        <div
          aria-hidden="true"
          data-testid="phone-rating-stars"
          className="grid min-h-11 grid-cols-5 items-center rounded-lg text-center text-[var(--theme-text-muted)] peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-[var(--theme-focus-ring)] md:hidden"
          onClick={(event) => {
            if (disabled) return
            const { left, width } = event.currentTarget.getBoundingClientRect()
            if (!width) return
            const halfSteps = Math.ceil(((event.clientX - left) / width) * 10)
            inputRef.current?.focus({ preventScroll: true })
            onChange(String(Math.min(10, Math.max(1, halfSteps)) / 2))
          }}
        >
          {[0, 1, 2, 3, 4].map((offset) => {
            const fill = Math.min(1, Math.max(0, (value ?? 0) - offset))
            return (
              <span key={offset} className="flex justify-center">
                <span className="relative">
                  <OutlineStar className="size-8" />
                  <span
                    className="absolute inset-y-0 left-0 overflow-hidden text-[var(--theme-personal-accent)]"
                    style={{ width: `${fill * 100}%` }}
                  >
                    <SolidStar className="size-8 max-w-none" />
                  </span>
                </span>
              </span>
            )
          })}
        </div>
      )}
      {likedThreshold != null && (
        <div className="relative h-5">
          <span aria-hidden="true" className="absolute top-0 h-1 border-s border-[var(--theme-focus-ring)]" style={{ left: `${(likedThreshold - 0.5) / 4.5 * 100}%` }} />
          <span className="absolute top-1 whitespace-nowrap text-xs" style={{ left: `${(likedThreshold - 0.5) / 4.5 * 100}%`, transform: `translateX(-${(likedThreshold - 0.5) / 4.5 * 100}%)` }}>Liked {likedThreshold.toFixed(1)}</span>
        </div>
      )}
      {showScaleNote && <p className="text-[11px] text-[var(--theme-text-dim)]">0.5 – 5.0 in half steps</p>}
    </div>
  )
}
