import { useState, useMemo } from 'react'
import { resolveQueueMove } from '../utils/queuePosition'

interface PositionSliderThread {
  id: number
  title: string
  queue_position: number
  is_blocked?: boolean
}

interface PositionSliderProps {
  threads: PositionSliderThread[]
  currentThread: PositionSliderThread
  onPositionSelect: (position: number) => void
  onCancel: () => void
  /**
   * Authoritative number of active threads in the whole queue. When omitted the
   * loaded `threads` length is used, which keeps older callers and tests
   * working. The slider range always spans this total so a thread can be
   * repositioned beyond the currently loaded page (issue #2568).
   */
  queueSize?: number
}

/**
 * A visual position slider for repositioning threads in the queue.
 *
 * The slider spans the authoritative queue size rather than the loaded page,
 * so target positions beyond the fetched slice remain selectable. The preview
 * and the submitted position both come from `resolveQueueMove`, so the row the
 * preview shows at a position is exactly the position the request targets
 * (#7625).
 */
export default function PositionSlider({
  threads,
  currentThread,
  onPositionSelect,
  onCancel,
  queueSize,
}: PositionSliderProps) {
  const truncate = (text: string, maxLen = 20): string => {
    if (text.length <= maxLen) return text
    return text.slice(0, maxLen - 1) + '…'
  }

  const queueTotal = Math.max(queueSize ?? threads.length, 0)
  const maxPosition = Math.max(queueTotal - 1, 0)

  // Null means "still at the current position"; a value is an absolute
  // zero-based destination index chosen on the slider.
  const [sliderValue, setSliderValue] = useState<number | null>(null)

  // One computation builds both the preview order and the request target.
  const move = useMemo(
    () => resolveQueueMove(threads, currentThread.id, sliderValue, {
      maxIndex: maxPosition,
      fallbackPosition: currentThread.queue_position,
    }),
    [threads, currentThread.id, currentThread.queue_position, sliderValue, maxPosition],
  )
  const currentIndex = move.currentIndex
  const clampedValue = move.destinationIndex
  const formattedOffset = move.offset > 0 ? `+${move.offset}` : `${move.offset}`

  const threadsByPosition = useMemo(() => {
    return new Map(move.order.map((thread, index) => [index + 1, thread]))
  }, [move.order])

  // Get context positions (2-3 above and below current slider position).
  // Positions beyond the loaded page render as placeholders rather than being
  // dropped, so the preview still reflects the authoritative queue.
  const contextThreads = useMemo(() => {
    if (queueTotal <= 0) return []
    const contextRange = 2
    const targetPosition = clampedValue + 1
    const start = Math.max(1, targetPosition - contextRange)
    const end = Math.min(queueTotal, targetPosition + contextRange)

    const preview: Array<{ thread: PositionSliderThread | null; position: number }> = []
    for (let position = start; position <= end; position += 1) {
      preview.push({ thread: threadsByPosition.get(position) ?? null, position })
    }
    return preview
  }, [clampedValue, queueTotal, threadsByPosition])

  // Determine position context message. `threadsByPosition` is the order after
  // the move, so the moved entry sits at `clampedValue + 1`: its neighbours are
  // the entries at `clampedValue` and `clampedValue + 2`.
  const positionContext = useMemo(() => {
    if (clampedValue === currentIndex) {
      return 'Current position (no change)'
    }

    if (clampedValue === 0) {
      return 'Move to front of My Comics'
    }

    if (clampedValue === maxPosition) {
      return 'Move to back of My Comics'
    }

    const threadAbove = threadsByPosition.get(clampedValue)
    const threadBelow = threadsByPosition.get(clampedValue + 2)

    if (threadBelow && threadBelow.id !== currentThread.id) {
      if (threadAbove && threadAbove.id !== currentThread.id) {
        return `Between "${truncate(threadAbove.title)}" and "${truncate(threadBelow.title)}"`
      }
      return `Before "${truncate(threadBelow.title)}"`
    }

    if (threadAbove && threadAbove.id !== currentThread.id) {
      return `After "${truncate(threadAbove.title)}"`
    }

    return `Position ${clampedValue + 1}`
  }, [clampedValue, currentIndex, maxPosition, threadsByPosition, currentThread.id])

  const handleConfirm = () => {
    // The preview row and this target come from the same `move`.
    onPositionSelect(move.targetPosition)
  }

  return (
    <div className="space-y-6">
      {/* Header with direction labels */}
      <div className="flex justify-between text-xs text-[var(--theme-text-dim)]">
        <span>Front (Position 1)</span>
        <span>Back (Position {queueTotal})</span>
      </div>

      {/* Slider track */}
      <div className="relative py-4">
        <input
          type="range"
          min={0}
          max={maxPosition}
          value={clampedValue}
          onChange={(e) => setSliderValue(Number(e.target.value))}
          aria-label={`Position slider: ${clampedValue} of ${maxPosition}`}
          aria-valuemin={0}
          aria-valuemax={maxPosition}
          aria-valuenow={clampedValue}
          aria-valuetext={`Position ${clampedValue === 0 ? 'Front' : clampedValue === maxPosition ? 'Back' : clampedValue}`}
          className="w-full h-2 bg-[var(--theme-bg-hover)] rounded-full appearance-none cursor-pointer
            [&::-webkit-slider-thumb]:appearance-none
            [&::-webkit-slider-thumb]:w-5
            [&::-webkit-slider-thumb]:h-5
            [&::-webkit-slider-thumb]:rounded-full
            [&::-webkit-slider-thumb]:bg-[var(--theme-primary-action)]
            [&::-webkit-slider-thumb]:cursor-grab
            [&::-moz-range-thumb]:w-5
            [&::-moz-range-thumb]:h-5
            [&::-moz-range-thumb]:rounded-full
            [&::-moz-range-thumb]:bg-[var(--theme-primary-action)]
            [&::-moz-range-thumb]:border-0
            [&::-moz-range-thumb]:cursor-grab
            [&::-moz-range-thumb]:active:cursor-grabbing"
        />

        {/* Position marks positioned against the authoritative queue range */}
        <div className="absolute top-1/2 left-0 right-0 -translate-y-1/2 pointer-events-none px-[10px]">
          <div className="relative h-1.5">
            {move.ordered.map((thread, positionIndex) => {
              if (positionIndex > maxPosition) return null
              const left = maxPosition === 0 ? 0 : (positionIndex / maxPosition) * 100
              return (
                <div
                  key={thread.id}
                  style={{ left: `${left}%` }}
                  className={`absolute top-1/2 -translate-y-1/2 -translate-x-1/2 w-1.5 h-1.5 rounded-full transition-all ${
                    positionIndex === clampedValue
                      ? 'bg-[var(--theme-primary-action)] scale-150'
                      : positionIndex === currentIndex
                        ? 'bg-[var(--theme-primary-action-hover)]'
                        : 'bg-[var(--theme-border)]'
                  }`}
                />
              )
            })}
          </div>
        </div>
      </div>

      {/* Position indicator */}
      <div className="text-center">
        <div className="text-lg font-bold text-[var(--theme-text-primary)]">Position {clampedValue + 1}</div>
        <div className="text-sm text-[var(--theme-text-muted)] mt-1">{positionContext}</div>
      </div>

      {/* Context threads preview */}
      <div className="space-y-2">
        <h4 className="text-sm font-bold text-[var(--theme-text-primary)]">Preview</h4>
        <div className="surface-panel p-3 space-y-1 max-h-48 overflow-y-auto">
          {contextThreads.map(({ thread, position }) => {
            const isCurrentThread = thread?.id === currentThread.id
            const isTargetPosition = position - 1 === clampedValue

            return (
              <div
                key={thread?.id ?? `position-${position}`}
                data-testid="position-preview-row"
                data-position={position}
                className={`flex items-center gap-3 px-3 py-2 rounded-lg transition-all ${
                  isCurrentThread
                    ? 'bg-[var(--theme-comic-accent)]/20 border border-[var(--theme-comic-accent)]/40'
                    : isTargetPosition
                      ? 'bg-[var(--theme-comic-accent)]/10 border border-[var(--theme-comic-accent)]/30'
                      : 'bg-[var(--theme-bg-hover)]'
                }`}
              >
                <span className="text-[10px] font-bold text-[var(--theme-text-dim)] w-6">{position}</span>
                <span
                  className={`text-sm flex-1 truncate ${
                    isCurrentThread
                      ? 'text-[var(--theme-comic-accent)] font-bold'
                      : thread
                        ? 'text-[var(--theme-text-primary)]'
                        : 'text-[var(--theme-text-dim)]'
                  }`}
                >
                  {thread ? thread.title : `Position ${position}`}
                </span>
                {isCurrentThread && (
                  <span className="text-xs font-bold text-[var(--theme-comic-accent)]">Moving</span>
                )}
                {isCurrentThread && move.offset !== 0 && (
                  <span
                    data-testid="position-slider-offset"
                    className="text-xs font-bold text-[var(--theme-comic-accent)]"
                  >
                    {formattedOffset}
                  </span>
                )}
              </div>
            )
          })}
        </div>
      </div>

      {/* Action buttons */}
      <div className="flex gap-3">
        <button
          type="button"
          onClick={onCancel}
          data-testid="position-slider-cancel"
          className="flex-1 min-h-11 bg-[var(--theme-bg-hover)] border border-[var(--theme-border)] rounded-xl text-sm font-bold text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] transition-all"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={handleConfirm}
          disabled={clampedValue === currentIndex}
          data-testid="position-slider-confirm"
          className={`flex-1 min-h-11 bg-[var(--theme-bg-hover)] border border-[var(--theme-border)] rounded-xl text-sm font-bold transition-all hover:bg-[var(--theme-bg-hover)] ${
            clampedValue === currentIndex
              ? 'opacity-30 cursor-not-allowed'
              : 'opacity-100 cursor-pointer'
          }`}
        >
          Confirm
        </button>
      </div>
    </div>
  )
}
