import { rollSecondaryActionClass } from '../actionClasses'

interface RollErrorNoticeProps {
  message: string
  /** Optional recovery offered only for the exhausted-library message. */
  onResetDice?: () => void
  className?: string
}

/**
 * The one alert for Roll's page-level error channel, shared by the rating
 * workspace and the idle Roll board. A refused landing (for example, an
 * authoritative result that matches no displayed face) must be visible even
 * when it never opens Rate (#6793). Presentation only: the caller owns the
 * message and any recovery action.
 */
export function RollErrorNotice({ message, onResetDice, className = '' }: RollErrorNoticeProps) {
  if (!message) return null
  return (
    <div
      id="error-message"
      role="alert"
      data-testid="roll-error-notice"
      className={`text-center text-[10px] font-bold text-[var(--theme-error)] ${className}`}
    >
      {message}
      {message.startsWith('No other comics can be rolled right now.') && onResetDice ? (
        <button type="button" className={`${rollSecondaryActionClass} mt-2`} onClick={onResetDice}>
          Reset Dice
        </button>
      ) : null}
    </div>
  )
}
