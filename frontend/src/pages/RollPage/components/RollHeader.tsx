import type { ReactNode } from 'react'
import { ChevronDownIcon } from '@heroicons/react/24/outline'
import OverflowMenu from '../../../components/OverflowMenu'
import { DICE_LADDER } from '../../../components/diceLadder'
import type { RollPoolThread } from '../../../types/roll'
import {
  ROLL_WORKSPACE_GUTTER,
  ROLL_WORKSPACE_MAX_WIDTH,
  ROLL_WORKSPACE_TRACKS,
} from '../workspaceLayout'
import type { DieStateResponse } from '../../../services/rollResourcesApi'

/**
 * Presentation shared by both renderings of the one Back to queue action
 * (#6671). The header keeps it on desktop and in manual Rate; the winning
 * Rate stage renders the same control over the cover on phones, where #6663
 * can put a scrim behind it. Each call site owns only its responsive
 * display/position, so the two renderings cannot drift apart while exactly
 * one of them is exposed at any width.
 */
export const ROLL_BACK_ACTION_CLASSES =
  'min-h-11 items-center gap-2 rounded-lg border border-[var(--theme-border)] px-3 py-1.5 text-xs font-semibold text-[var(--theme-text-muted)] transition-colors hover:border-[var(--theme-comic-accent)] hover:text-[var(--theme-text-primary)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]'

interface RollHeaderProps {
  currentDie: number
  pool: RollPoolThread[]
  isRatingView: boolean
  manualRead?: boolean
  setDiePending: boolean
  onSetDie: (die: number) => Promise<boolean> | boolean
  onOpenOverride: () => void
  onOpenDieModal: () => void
  /** Opens the existing whole-queue shuffle confirmation (#6939). */
  onShuffle?: () => void
  shufflePending?: boolean
  onBackToQueue?: () => void
  dieState?: DieStateResponse | null
  /**
   * The Filters trigger and its active-filter chips (#6938), assembled into
   * the idle toolbar row beside the die-size selector and overflow (#6941).
   * The rating header never renders it.
   */
  filters?: ReactNode
}

/**
 * Active-session header: die ladder controls, the die readout, and the
 * manual-override entry point. Purely presentational; all mutation and data
 * ownership stays in the page feature modules.
 *
 * Visual hierarchy (issue #2087 deslop + #2197 action clarity + #2304 mode-state grammar):
 *   1. Begin        - the Roll CTA under the die is the single dominant primary
 *                      action for the default happy path (#2197)
 *   2. die-size selection  - one compact current-size menu trigger at every
 *                      width (#6937); the menu is a choice list, not the
 *                      Reset Dice dialog
 *   3. More Roll actions - Reset Dice, Pick manually and Shuffle queue (#6939)
 *
 * Rating chrome (issue #2712): the rating workspace is the visual contract, so
 * the header resolves to the same bounded shell and the same Comic/Decision
 * tracks as `RatingView`. That is what lets the accent rule belong to the
 * Comic region and stop at the division instead of running beneath the queue
 * action, and what keeps the header edges aligned with the composition.
 *
 * Die-state convention: the die is one event-derived value, not a pinned mode,
 * so the trigger shows the current die as its label, the menu marks it
 * checked, and there is no Auto/Manual segment to select (#4353).
 *
 * Secondary actions (issue #6939): Reset Dice, Pick manually and Shuffle queue
 * share one More Roll actions menu at every width, so the die stage owns the
 * viewport and the header stays one row (#6027).
 *
 * Idle toolbar assembly (#6941): the heading, current die, Filters and
 * overflow form one row at every width (the heading stays screen-reader-only
 * below `md`), and the compact status line renders immediately below the
 * header, so idle controls plus status stay within the 110px desktop /
 * 120px phone budget above the dice stage. Popovers and sheets overlay that
 * row instead of reserving vertical space in it.
 * Size selection itself is the same single trigger at every width (#6937):
 * no desktop ladder, no phone dialog picker, and no standalone die label.
 * The trigger value is always the authoritative die (`dieState` falling back
 * to `currentDie`), never local state, so a pending or failed set-die request
 * cannot make the selector claim a size the server has not committed.
 */
export function RollHeader({
  currentDie,
  pool,
  isRatingView,
  manualRead = false,
  setDiePending,
  onSetDie,
  onOpenOverride,
  onOpenDieModal,
  onShuffle,
  shufflePending = false,
  onBackToQueue,
  dieState,
  filters,
}: RollHeaderProps) {
  const effectiveDie = dieState?.die ?? currentDie
  // #6671: while the winning cover owns Rate, the phone copy of the queue
  // action lives on the Rate stage instead of here, so the header action is
  // display-only below `md` (the same CSS breakpoint the stage copy uses).
  // Desktop and manual Rate keep the header action exactly where it is.
  const backActionOnCover = isRatingView && !manualRead
  // Scoped ladder is authoritative when present; the static ladder remains
  // the fallback while the die-state query settles or fails.
  const effectiveLadder =
    dieState?.ladder && dieState.ladder.length > 0 ? dieState.ladder : DICE_LADDER

  // The page title, its supporting copy, and the die-context notices share one
  // block so the die view keeps its existing header copy and the rating view can
  // anchor the accent rule to the same edges as the workspace.
  const identityBlock = (
    <div className="min-w-0">
      {/* Semantic heading stays for every reader; the label is visually quiet
          on phones so the die owns the viewport (#6027/#6045). */}
      <h1 className="sr-only text-xl font-black tracking-tighter text-glow md:not-sr-only md:text-2xl">
        Roll
      </h1>
      {isRatingView ? (
        <span
          data-testid="roll-header-subtitle"
          className="block text-xs text-[var(--theme-text-muted)]"
        >
          {manualRead ? 'A comic you chose from your library' : 'A random comic from your library'}
        </span>
      ) : null}
    </div>
  )

  return (
    <header
      data-testid="roll-header"
      className={`shrink-0 z-10 ${isRatingView ? 'px-3 py-1 md:px-4 md:py-4' : 'px-2 py-1 md:px-3 md:py-2'}`}
    >
      {isRatingView ? (
        // The same tracks and shell as `RatingView`: the title/subtitle sit on
        // the Comic side, the queue action sits on the Decision side, and the
        // accent rule spans the Comic track and stops at the division.
        <div
          data-testid="roll-header-workspace"
          className={`grid w-full items-start ${ROLL_WORKSPACE_MAX_WIDTH} ${ROLL_WORKSPACE_GUTTER} ${ROLL_WORKSPACE_TRACKS}`}
        >
          <div className="min-w-0">
            {identityBlock}
            <div
              aria-hidden="true"
              data-testid="roll-header-accent-rule"
              className="mt-2 h-px w-full bg-[var(--theme-comic-accent)] opacity-60"
            />
          </div>
          {onBackToQueue && (
            <div className="flex min-w-0 flex-wrap items-start gap-2">
              {!manualRead && (
                <button type="button" onClick={onOpenOverride} className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold">
                  Pick manually
                </button>
              )}
              <button
                type="button"
                onClick={onBackToQueue}
                data-testid="roll-back-to-queue"
                className={`${backActionOnCover ? 'hidden md:flex' : 'flex'} ${ROLL_BACK_ACTION_CLASSES}`}
              >
                <span aria-hidden="true" className="text-xs">
                  &larr;
                </span>
                Back to queue
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="flex items-center justify-between gap-x-3">
          {identityBlock}
          <div className="flex min-w-0 flex-wrap items-center justify-end gap-2">
            <div id="die-selector" data-roll-die-selector="primary" className="flex min-w-0 flex-wrap items-center gap-2">
              {/* One compact current-size trigger at every width (#6937). The
                  existing OverflowMenu owns menu keyboard behavior, Escape
                  and focus restoration; this call site only maps the
                  authoritative ladder and die onto checked choice items. */}
              <OverflowMenu
                label={`Current die d${effectiveDie}`}
                triggerTestId="roll-die-size-trigger"
                triggerDescribedBy="roll-die-size-help"
                triggerContent={(
                  <>
                    <span className="text-sm font-semibold">d{effectiveDie}</span>
                    <ChevronDownIcon aria-hidden="true" className="h-4 w-4" />
                  </>
                )}
                triggerClassName="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center gap-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm font-semibold text-[var(--theme-text-primary)] transition-colors hover:border-[var(--theme-comic-accent)] hover:text-[var(--theme-comic-accent)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                items={effectiveLadder.map((die) => ({
                  key: `die-${die}`,
                  label: `d${die}`,
                  checked: die === effectiveDie,
                  disabled: setDiePending,
                  onSelect: () => {
                    // Re-picking the checked size is a close, not a request.
                    if (die !== effectiveDie) {
                      void onSetDie(die)
                    }
                  },
                }))}
              />
              <span id="roll-die-size-help" className="sr-only">
                The die picks randomly from the series in play. Sizes run{' '}
                {effectiveLadder.map((die) => `d${die}`).join('→')} — a larger die means
                more series in the roll.
              </span>
            </div>
            {filters}
            {/* One More Roll actions menu at every width (#6939): the three idle
                secondary actions each open their existing dialog, so opening
                the menu or cancelling a dialog never mutates anything. */}
            <OverflowMenu
              label="More Roll actions"
              triggerTestId="roll-header-overflow"
              items={[
                {
                  key: 'reset-dice',
                  label: 'Reset Dice',
                  ariaLabel: 'Reset Dice',
                  disabled: setDiePending,
                  onSelect: onOpenDieModal,
                },
                {
                  key: 'pick-manually',
                  label: 'Pick manually',
                  ariaLabel: 'Pick manually',
                  description: 'Pick a specific series for the next result.',
                  onSelect: onOpenOverride,
                },
                ...(onShuffle
                  ? [{
                      key: 'shuffle-queue',
                      label: 'Shuffle queue',
                      ariaLabel: 'Shuffle queue',
                      description: 'Randomizes your complete active queue.',
                      disabled: shufflePending || pool.length < 2,
                      onSelect: onShuffle,
                    }]
                  : []),
              ]}
            />
          </div>
        </div>
      )}
    </header>
  )
}
