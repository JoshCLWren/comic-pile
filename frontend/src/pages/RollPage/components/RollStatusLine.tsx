import Tooltip from '../../../components/Tooltip'
import type { RollPoolStatus } from '../useRollCommittedPool'

interface RollStatusLineProps {
  poolStatus: RollPoolStatus
  /**
   * Comics actually in play: mapped, eligible and not filtered out. Null while
   * a refetch is recomputing a count no read has named yet, so the line shows
   * an updating state instead of claiming zero (#7626).
   */
  inPlay: number | null
  dieSize?: number
  /** Snoozed series currently offsetting the pool; 0 hides the offset. */
  snoozedOffset: number
  /** The die is at the top of the ladder while series are snoozed. */
  atMaxDie: boolean
  /**
   * Faces of the active die that carry a special action instead of a comic,
   * from the authoritative face plan (#6791). Reported separately from the
   * die size; only annotates the vacancy note when actions occupy faces (#6793).
   */
  actionFaceCount?: number
}

/**
 * The one idle Roll status region (#6940). It reports the comics actually in
 * play, not the die size, so a d20 with fewer candidates (or with special
 * faces, #6793) still says how many comics can come up. The snoozed offset and
 * the max-size explanation appear only when they apply. The line sits
 * immediately below the idle toolbar (#6941), which carries the Filters
 * control, so the die stage keeps the viewport.
 *
 * Presentation only: every count and condition is computed by the caller from
 * the existing pool, snooze and die-state values.
 */
export function RollStatusLine({
  poolStatus,
  inPlay,
  dieSize,
  snoozedOffset,
  atMaxDie,
  actionFaceCount = 0,
}: RollStatusLineProps) {
  const unavailable = poolStatus === 'unavailable'
  const updating = poolStatus === 'updating'
  // A recomputed count is not an empty pool (#7626). Only a ready read may
  // report zero; while updating, keep the last named count or say it is
  // updating, never "0 comics".
  const countKnown = inPlay != null && (!updating || inPlay > 0)
  const fewerThanDie = poolStatus === 'ready' && inPlay != null && dieSize != null && inPlay > 0 && inPlay < dieSize

  return (
    <div
      data-testid="roll-status-line"
      className="cover-wall-backing mb-2 flex w-fit min-w-0 shrink-0 flex-wrap items-center gap-x-3 gap-y-1 px-1"
    >
      <div className="flex min-w-0 items-center gap-2">
        <span aria-hidden="true" className="h-2 w-2 shrink-0 rounded-full bg-[var(--theme-comic-accent)]" />
        <p className="text-sm font-semibold text-[var(--theme-text-primary)]">
          {unavailable
            ? 'Pool not current'
            : countKnown
              ? `${inPlay} ${inPlay === 1 ? 'comic' : 'comics'} in the pool`
              : 'Updating the pool…'}
        </p>
        {updating && countKnown ? (
          <span
            data-testid="roll-status-updating"
            className="text-[11px] font-semibold text-[var(--theme-text-muted)]"
          >
            Updating…
          </span>
        ) : null}
      </div>
      {!unavailable && (snoozedOffset > 0 || (atMaxDie && dieSize != null) || fewerThanDie) && (
        <details className="text-sm text-[var(--theme-text-muted)]">
          <summary className="cursor-pointer">Pool details</summary>
          {snoozedOffset > 0 && (
            <Tooltip content="Snoozed series are skipped, so the die reaches further down your queue.">
              <span
                data-testid="roll-status-snoozed-offset"
                className="cursor-help border-b border-dashed border-[var(--theme-border)] text-[11px] font-semibold text-[var(--theme-comic-accent)]"
              >
                +{snoozedOffset} snoozed offset
              </span>
            </Tooltip>
          )}
          {atMaxDie && dieSize != null && (
            <div data-testid="roll-status-max-die">
              <p>Max die</p>
              <p>The pool is at max size (d{dieSize}), so snoozing won&apos;t increase it further.</p>
            </div>
          )}
          {fewerThanDie && (
            <div data-smaller-than-die>
              <p>
                {inPlay} of {dieSize} faces in play
              </p>
              <p>
                {actionFaceCount > 0
                  ? `${inPlay} of d${dieSize} faces show an in-play series and ${actionFaceCount} carry a special action — the roll picks among all ${dieSize} faces.`
                  : `Only ${inPlay} of d${dieSize} faces are mapped to an in-play series — the roll picks among these visible faces.`}
              </p>
            </div>
          )}
        </details>
      )}
    </div>
  )
}
