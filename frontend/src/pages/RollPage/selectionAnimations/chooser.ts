import {
  NON_DIE_SELECTION_ANIMATIONS,
  SUPPORTED_DIE_SIZES,
  type NonDieSelectionAnimation,
  type SelectionAnimationChoice,
  type SelectionAnimationPreference,
  type SelectionAnimationUnlockContext,
} from './types'

const SUPPORTED_DIE_SIZE_SET = new Set<number>(SUPPORTED_DIE_SIZES)

function isSupportedDiePoolSize(poolSize: number): boolean {
  return SUPPORTED_DIE_SIZE_SET.has(poolSize)
}

function unlockedNonDieAnimations(
  unlock: SelectionAnimationUnlockContext | null | undefined,
): NonDieSelectionAnimation[] {
  // History unavailable: fall back to the always-unlocked set (spec).
  if (!unlock) return ['wheel']

  const unlocked: NonDieSelectionAnimation[] = ['wheel']
  if (unlock.completedReads >= 10) unlocked.push('longbox')
  if (unlock.completedReads >= 25 && unlock.distinctSeriesRead >= 3) unlocked.push('deck')
  if (unlock.completedReads >= 50 && unlock.distinctSeriesRead >= 7) unlocked.push('grid')
  return unlocked
}

function rotateNonDie(
  eligible: readonly NonDieSelectionAnimation[],
  completedRollCount: number,
): NonDieSelectionAnimation {
  if (eligible.length === 0) return 'wheel'
  const index = ((completedRollCount % eligible.length) + eligible.length) % eligible.length
  return eligible[index] ?? 'wheel'
}

/**
 * Choose the selection animation for a roll.
 *
 * The result is decided by the server before playback; this chooser only
 * decides how to present that already-decided result. It never performs
 * randomness and never waits on the network.
 */
export function chooseSelectionAnimation(options: {
  poolSize: number
  preference?: SelectionAnimationPreference | null
  unlock?: SelectionAnimationUnlockContext | null
}): SelectionAnimationChoice {
  const { poolSize, unlock } = options
  const preference = options.preference ?? 'auto'

  if (poolSize <= 0) {
    return { id: 'die', reason: 'empty-pool' }
  }

  // Die is the signature animation and always wins for die-matching pools.
  if (isSupportedDiePoolSize(poolSize)) {
    return { id: 'die', reason: 'die-matching-pool' }
  }

  const eligible = unlockedNonDieAnimations(unlock)
  const isNonDiePreference = (value: SelectionAnimationPreference): value is NonDieSelectionAnimation =>
    NON_DIE_SELECTION_ANIMATIONS.some((candidate) => candidate === value)

  if (isNonDiePreference(preference) && eligible.includes(preference)) {
    return { id: preference, reason: 'preferred' }
  }

  const completedRollCount = unlock?.completedRollCount ?? 0
  return {
    id: rotateNonDie(eligible, completedRollCount),
    reason: 'rotation',
  }
}

export function isDieSelectionAnimation(choice: SelectionAnimationChoice): boolean {
  return choice.id === 'die'
}

/** Read the user's stored selection-animation preference (localStorage). */
export function readSelectionAnimationPreference(): SelectionAnimationPreference {
  const v = localStorage.getItem('comic-pile-selection-animation-preference')
  return v === 'auto' || v === 'die' || v === 'wheel' || v === 'longbox' || v === 'deck' || v === 'grid' ? v : 'auto'
}

/** Read the unlock override from localStorage (all = everything unlocked). */
export function readSelectionAnimationUnlock(): SelectionAnimationUnlockContext | null {
  const raw = localStorage.getItem('comic-pile-selection-animation-unlock')
  return raw === 'all' ? { completedReads: 999, distinctSeriesRead: 999, completedRollCount: 0 } : null
}
