import OverflowMenu from '../../../components/OverflowMenu'
import Tooltip from '../../../components/Tooltip'
import GlossaryLink from '../../../components/GlossaryLink'
import { DICE_LADDER } from '../../../components/diceLadder'
import type { RollBootstrapThread } from '../../../types/rollBootstrap'
import {
  ROLL_WORKSPACE_GUTTER,
  ROLL_WORKSPACE_MAX_WIDTH,
  ROLL_WORKSPACE_TRACKS,
} from '../workspaceLayout'
import type { DieStateResponse } from '../../../generated/nativeV2Client'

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
  dieSize: number
  snoozedThreads: Array<{ id: number; title: string }>
  pool: RollBootstrapThread[]
  isRatingView: boolean
  manualRead?: boolean
  setDiePending: boolean
  onSetDie: (die: number) => Promise<boolean> | boolean
  onOpenOverride: () => void
  onOpenDieModal: () => void
  onBackToQueue?: () => void
  dieState?: DieStateResponse | null
}

/**
 * Active-session header: die ladder controls, the die readout, and the
 * manual-override entry point. Purely presentational; all mutation and data
 * ownership stays in the page feature modules.
 *
 * Visual hierarchy (issue #2087 deslop + #2197 action clarity + #2304 mode-state grammar):
 *   1. Begin        - the Roll CTA under the die is the single dominant primary
 *                      action for the default happy path (#2197)
 *   2. die-size selection  - one segmented-control group; items have no border
 *   3. manual pick   - demoted to a secondary control in the header row (#2197)
 *
 * Rating chrome (issue #2712): the rating workspace is the visual contract, so
 * the header resolves to the same bounded shell and the same Comic/Decision
 * tracks as `RatingView`. That is what lets the accent rule belong to the
 * Comic region and stop at the division instead of running beneath the queue
 * action, and what keeps the header edges aligned with the composition.
 *
 * Die-state convention: the die is one event-derived value, not a pinned mode,
 * so the ladder shows the current die as the single selected segment and there
 * is no Auto/Manual segment to select (#4353).
 *
 * Phone density (issue #6027): the die stage owns the viewport, so the header
 * keeps one row of always-visible controls (`Pick manually` stays visible) while
 * `Reset Dice` collapses into an accessible overflow menu. The breakpoint is
 * expressed in CSS so a resize never needs a re-render to stay correct.
 */
export function RollHeader({
  currentDie,
  dieSize,
  snoozedThreads,
  pool,
  isRatingView,
  manualRead = false,
  setDiePending,
  onSetDie,
  onOpenOverride,
  onOpenDieModal,
  onBackToQueue,
  dieState,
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
  const maxLadderDie = effectiveLadder[effectiveLadder.length - 1]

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
      ) : (
        <>
          {snoozedThreads.length > 0 && effectiveDie >= maxLadderDie && (
            <div className="mt-1 flex items-center gap-2">
              <span className="text-xs text-[var(--theme-text-muted)]">
                pool at max size (d{dieSize}) - snoozing won&apos;t increase it further
              </span>
            </div>
          )}
          {snoozedThreads.length > 0 && pool.length + snoozedThreads.length > dieSize && (
            <div className="mt-1 flex items-center gap-2">
              <Tooltip content="Snoozed offset">
                <span className="modifier-badge cursor-help border-b border-dashed border-[var(--theme-border)] text-[10px] font-black text-[var(--theme-comic-accent)]">
                  +{snoozedThreads.length}
                </span>
              </Tooltip>
              <Tooltip content="Snoozed offset active">
                <span className="cursor-help border-b border-dashed border-[var(--theme-border)] text-xs text-[var(--theme-text-muted)]">
                  offset active
                </span>
              </Tooltip>
            </div>
          )}
        </>
      )}
    </div>
  )

  return (
    <header
      data-testid="roll-header"
      className={`shrink-0 z-10 py-1 md:py-4 ${isRatingView ? 'px-3 md:px-4' : 'px-2 md:px-3'}`}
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
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
          {identityBlock}
          <div className="flex min-w-0 flex-wrap items-center justify-end gap-x-2 gap-y-2 w-full lg:w-auto">
            <div id="die-selector" data-roll-die-selector="primary" className="flex min-w-0 flex-wrap items-center gap-2">
              <div
                className="hidden min-w-0 flex-wrap items-center gap-x-0 gap-y-1 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] p-0.5 md:flex"
                role="group"
                aria-label="Die sizes"
              >
                {effectiveLadder.map((die) => {
                  const selected = die === effectiveDie
                  return (
                    <button
                      key={die}
                      type="button"
                      onClick={() => onSetDie(die)}
                      disabled={setDiePending}
                      aria-pressed={selected}
                      className={`die-btn min-h-11 min-w-11 rounded-lg px-2 text-sm font-semibold transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${selected
                        ? 'bg-[var(--theme-primary-action)]/15 text-[var(--theme-comic-accent)]'
                        : 'text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)]'}`}
                    >
                      d{die}
                    </button>
                  )
                })}
              </div>
              <div className="md:hidden">
                <button
                  type="button"
                  onClick={onOpenDieModal}
                  aria-haspopup="dialog"
                  aria-label={`Current die d${effectiveDie}`}
                  className="min-h-11 min-w-11 rounded-xl border border-transparent bg-[var(--theme-primary-action)] px-3 py-1 text-[var(--theme-primary-action-text)] transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                >
                  <span className="block text-sm font-semibold">d{effectiveDie}</span>
                </button>
              </div>
              <div className="hidden items-center md:flex">
                <Tooltip content="The die picks randomly from the series in play. Sizes run d2→d4→d6→d8→d10→d12→d20 — a larger die means more series in the roll.">
                  <GlossaryLink id="die-size">
                    <span id="header-die-label" className="cursor-help border-b border-dashed border-[var(--theme-border)] text-[10px] font-black text-[var(--theme-comic-accent)]">
                      d{effectiveDie}
                    </span>
                  </GlossaryLink>
                </Tooltip>
              </div>
            </div>
            {/* Phones keep one control row: the tertiary die reset moves into the
                shared overflow menu instead of wrapping onto its own line, while
                the same button stays direct on pointer/desktop layouts (#6027). */}
            <button
              type="button"
              onClick={onOpenDieModal}
              disabled={setDiePending}
              aria-haspopup="dialog"
              className="hidden md:inline-flex min-h-11 items-center rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-1.5 text-sm font-semibold text-[var(--theme-text-primary)] focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Reset Dice
            </button>
            <div className="md:hidden">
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
                ]}
              />
            </div>
            <Tooltip content="Pick a specific series for the next result.">
              <button
                type="button"
                onClick={onOpenOverride}
                data-roll-primary-action="pick-manually"
                aria-haspopup="dialog"
                className="min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-1.5 text-sm font-semibold text-[var(--theme-text-primary)] transition-colors hover:border-[var(--theme-comic-accent)]/40 hover:text-[var(--theme-comic-accent)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] md:px-4 md:py-2"
              >
                Pick manually
              </button>
            </Tooltip>
          </div>
        </div>
      )}
    </header>
  )
}
