import { useEffect, useRef } from 'react'
import { useResponsive } from '../../../utils/responsive'
import LazyDice3D from '../../../components/LazyDice3D'
import Tooltip from '../../../components/Tooltip'
import GlossaryLink from '../../../components/GlossaryLink'
import { DICE_LADDER } from '../../../components/diceLadder'
import type { DiceSide } from '../../../components/diceTypes'
import type { RollBootstrapResponse, RollBootstrapThread, SessionModeState } from '../../../types/rollBootstrap'
import {
  ROLL_WORKSPACE_GUTTER,
  ROLL_WORKSPACE_MAX_WIDTH,
  ROLL_WORKSPACE_TRACKS,
} from '../workspaceLayout'
import { ReadingModeControl } from './ReadingModeControl'
import type { DieStateResponse } from '../../../generated/nativeV2Client'

interface RollHeaderProps {
  bootstrap: RollBootstrapResponse
  currentDie: number
  dieSize: number
  displayDie: DiceSide
  snoozedThreads: RollBootstrapThread[]
  pool: RollBootstrapThread[]
  isRatingView: boolean
  setDiePending: boolean
  onSetDie: (die: number) => Promise<boolean> | boolean
  onOpenOverride: () => void
  onOpenDieModal: () => void
  onBackToQueue?: () => void
  dieState?: DieStateResponse | null
  onShuffle?: () => void
  shuffleDisabled?: boolean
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
 *   3. reading mode - the ReadingModeControl remains a quiet status chip
 *   4. manual pick   - demoted to a secondary control in the header row (#2197)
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
 */
export function RollHeader({
  bootstrap,
  currentDie,
  dieSize,
  displayDie,
  snoozedThreads,
  pool,
  isRatingView,
  setDiePending,
  onSetDie,
  onOpenOverride,
  onOpenDieModal,
  onBackToQueue,
  dieState,
  onShuffle,
  shuffleDisabled = false,
}: RollHeaderProps) {
  const { isMobile } = useResponsive()
  const overflowRef = useRef<HTMLDetailsElement>(null)

  useEffect(() => {
    if (!isMobile || isRatingView) return
    const closeOutside = (event: PointerEvent) => {
      const menu = overflowRef.current
      if (menu?.open && event.target instanceof Node && !menu.contains(event.target)) {
        menu.open = false
      }
    }
    const closeOnEscape = (event: KeyboardEvent) => {
      const menu = overflowRef.current
      if (event.key !== 'Escape' || !menu?.open) return
      event.preventDefault()
      menu.open = false
      menu.querySelector('summary')?.focus()
    }
    document.addEventListener('pointerdown', closeOutside)
    document.addEventListener('keydown', closeOnEscape)
    return () => {
      document.removeEventListener('pointerdown', closeOutside)
      document.removeEventListener('keydown', closeOnEscape)
    }
  }, [isMobile, isRatingView])
  const effectiveDie = dieState?.die ?? currentDie
  // Scoped ladder is authoritative when present; the static ladder remains
  // the fallback while the die-state query settles or fails.
  const effectiveLadder =
    dieState?.ladder && dieState.ladder.length > 0 ? dieState.ladder : DICE_LADDER
  const maxLadderDie = effectiveLadder[effectiveLadder.length - 1]
  const rawMode = bootstrap.session_mode
  const sessionMode: SessionModeState | null | undefined = rawMode
    ? {
        bandwidth: rawMode.active_bandwidth,
        intent: rawMode.active_intent,
        source: rawMode.bandwidth_source,
        confidence: rawMode.bandwidth_confidence,
        version: rawMode.bandwidth_version,
      }
    : null

  // The page title, its supporting copy, and the die-context notices share one
  // block so the die view keeps its existing header copy and the rating view can
  // anchor the accent rule to the same edges as the workspace.
  const identityBlock = (
    <div className="min-w-0">
      <h1 className={`text-xl font-black uppercase tracking-tighter text-glow md:text-2xl ${isRatingView ? '' : 'sr-only md:not-sr-only'}`}>
        Roll
      </h1>
      {isRatingView ? (
        <span
          data-testid="roll-header-subtitle"
          className="block text-[10px] font-bold uppercase tracking-widest text-stone-500"
        >
          A random comic from your library
        </span>
      ) : (
        <>
          {snoozedThreads.length > 0 && effectiveDie >= maxLadderDie && (
            <div className="mt-1 flex items-center gap-2">
              <span className="text-[9px] uppercase tracking-wider text-stone-500">
                pool at max size (d{dieSize}) - snoozing won&apos;t increase it further
              </span>
            </div>
          )}
          {snoozedThreads.length > 0 && pool.length + snoozedThreads.length > dieSize && (
            <div className="mt-1 flex items-center gap-2">
              <Tooltip content="Snoozed offset">
                <span className="modifier-badge cursor-help border-b border-dashed border-stone-600 text-[10px] font-black text-amber-500">
                  +{snoozedThreads.length}
                </span>
              </Tooltip>
              <Tooltip content="Snoozed offset active">
                <span className="cursor-help border-b border-dashed border-stone-600 text-[9px] uppercase tracking-wider text-stone-500">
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
      className={`shrink-0 z-10 md:py-4 ${isRatingView ? 'px-3 py-3 md:px-4' : 'px-0 py-1 md:px-3'}`}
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
            <div className="flex min-w-0 items-start">
              <button
                type="button"
                onClick={onBackToQueue}
                data-testid="roll-back-to-queue"
                className="flex min-h-11 items-center gap-2 rounded-lg border border-[var(--theme-border)] px-3 py-1.5 text-[10px] font-black uppercase tracking-widest text-stone-400 transition-colors hover:border-stone-500 hover:text-stone-200 focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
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
        <div className="roll-header-layout flex flex-wrap items-center justify-between gap-x-3 gap-y-2">
          {identityBlock}
          <div className="roll-header-controls flex min-w-0 flex-wrap items-center justify-end gap-x-2 gap-y-2 w-full lg:w-auto">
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
                      className={`die-btn min-h-11 min-w-11 rounded-lg px-2 text-[10px] font-black transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] ${selected
                        ? 'bg-[var(--theme-primary-action)]/15 text-[var(--theme-comic-accent)]'
                        : 'text-stone-400 hover:bg-white/5 hover:text-stone-200'}`}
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
                  className="min-h-11 min-w-11 rounded-xl border border-transparent bg-[var(--theme-primary-action)] px-3 py-1 text-stone-900 transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
                >
                  <span className="block text-[11px] font-black">d{effectiveDie}</span>
                </button>
              </div>
              <div className="hidden items-center gap-2 md:flex">
                <div className="relative flex items-center justify-center" style={{ width: '40px', height: '40px' }}>
                  <div className="h-full w-full">
                    <LazyDice3D
                      sides={displayDie}
                      value={1}
                      isRolling={false}
                      showValue={false}
                      color={0xffffff}
                    />
                  </div>
                </div>
                <div className="text-right">
                  <Tooltip content="The die picks randomly from the series in play. Sizes run d2→d4→d6→d8→d10→d12→d20 — a larger die means more series in the roll.">
                    <GlossaryLink id="die-size">
                      <span className="cursor-help border-b border-dashed border-stone-600 text-[8px] font-black uppercase tracking-wider text-stone-500">
                        Die
                      </span>
                    </GlossaryLink>
                  </Tooltip>
                  <span id="header-die-label" className="block text-[10px] font-black text-[var(--theme-comic-accent)]">
                    d{effectiveDie}
                  </span>
                </div>
              </div>
            </div>
            {!isMobile && <button
              type="button"
              onClick={onOpenDieModal}
              disabled={setDiePending}
              aria-haspopup="dialog"
              className="hidden md:inline-flex items-center min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-1.5 text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-primary)] focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]"
            >
              Reset Dice
            </button>}
            <ReadingModeControl mode={sessionMode} />
            {isMobile && onShuffle && (
              <button type="button" onClick={onShuffle} disabled={shuffleDisabled}
                aria-label="Shuffle queue" aria-describedby="shuffle-queue-description"
                className="md:hidden min-h-11 rounded-lg border border-[var(--theme-border)] px-2 text-xs font-bold disabled:opacity-50">
                Shuffle
              </button>
            )}
            {isMobile && <details ref={overflowRef} className="roll-header-overflow relative md:hidden">
              <summary aria-label="More Roll actions" className="grid min-h-11 min-w-11 cursor-pointer list-none place-items-center rounded-lg border border-[var(--theme-border)] text-xl focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]">⋯</summary>
              <button type="button" disabled={setDiePending} aria-haspopup="dialog"
                onClick={(event) => {
                  event.currentTarget.closest('details')?.removeAttribute('open')
                  onOpenDieModal()
                }}
                className="absolute right-0 z-20 min-h-11 whitespace-nowrap rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 text-sm font-bold">
                Reset Dice
              </button>
            </details>}
            <Tooltip content="Pick a specific series for the next result.">
              <button
                type="button"
                onClick={onOpenOverride}
                data-roll-primary-action="pick-manually"
                aria-haspopup="dialog"
                className="roll-manual-pick min-h-11 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] px-3 py-1.5 text-[10px] font-black uppercase tracking-widest text-[var(--theme-text-primary)] transition-colors hover:border-[var(--theme-comic-accent)]/40 hover:text-[var(--theme-comic-accent)] focus:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)] md:px-4 md:py-2"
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
