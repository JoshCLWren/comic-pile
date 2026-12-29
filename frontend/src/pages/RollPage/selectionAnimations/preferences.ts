import type { SelectionAnimationPreference, SelectionAnimationUnlockContext } from './types'

const PREF_KEY = 'comic-pile-selection-animation-preference:v1'
const UNLOCK_KEY = 'comic-pile-selection-animation-unlock:v1'

const VALID_PREFERENCES = new Set(['auto', 'die', 'wheel', 'longbox', 'deck', 'grid'])

export function readSelectionAnimationPreference(): SelectionAnimationPreference {
  try {
    const value = localStorage.getItem(PREF_KEY)
    if (value && VALID_PREFERENCES.has(value)) return value as SelectionAnimationPreference
  } catch {
    // Storage unavailable; fall back to default.
  }
  return 'auto'
}

export function readSelectionAnimationUnlock(): SelectionAnimationUnlockContext | null {
  try {
    const raw = localStorage.getItem(UNLOCK_KEY)
    if (!raw) return null
    const parsed = JSON.parse(raw) as Partial<SelectionAnimationUnlockContext>
    if (
      typeof parsed.completedReads !== 'number' ||
      typeof parsed.distinctSeriesRead !== 'number' ||
      typeof parsed.completedRollCount !== 'number'
    ) {
      return null
    }
    return {
      completedReads: parsed.completedReads,
      distinctSeriesRead: parsed.distinctSeriesRead,
      completedRollCount: parsed.completedRollCount,
    }
  } catch {
    return null
  }
}
