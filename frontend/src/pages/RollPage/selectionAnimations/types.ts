/** Supported physical die sizes. A pool whose count matches one uses the die. */
export const SUPPORTED_DIE_SIZES = [2, 4, 6, 8, 10, 12, 20] as const

export type SupportedDieSize = (typeof SUPPORTED_DIE_SIZES)[number]

/** Non-die selection animations, in stable rotation order. */
export const NON_DIE_SELECTION_ANIMATIONS = ['wheel', 'longbox', 'deck', 'grid'] as const

export type NonDieSelectionAnimation = (typeof NON_DIE_SELECTION_ANIMATIONS)[number]

export type SelectionAnimationId = 'die' | NonDieSelectionAnimation

/** Stored per-user preference (default: auto). */
export type SelectionAnimationPreference = 'auto' | SelectionAnimationId

/**
 * Durable history counts used for unlock rules. When unavailable, callers pass
 * null so the chooser falls back to the always-unlocked set.
 */
export interface SelectionAnimationUnlockContext {
  completedReads: number
  distinctSeriesRead: number
  completedRollCount: number
}

export interface SelectionAnimationChoice {
  /** The animation to play for this roll. */
  id: SelectionAnimationId
  /** Why this animation was chosen (useful for tests/diagnostics). */
  reason: 'empty-pool' | 'die-matching-pool' | 'preferred' | 'rotation' | 'fallback-wheel'
}
