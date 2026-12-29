import type { SelectionAnimationPreference, SelectionAnimationUnlockContext } from './types'

const PREF_KEY_V1 = 'comic-pile-selection-animation-preference:v1'
const PREF_KEY = 'selectionAnimationPreference'
const UNLOCK_KEY = 'comic-pile-selection-animation-unlock:v1'

const VALID_PREFERENCES = new Set(['auto', 'die', 'wheel', 'longbox', 'deck', 'grid'])

function isFiniteNumber(value: unknown): value is number {
  // SAFETY: numeric domain check at the JSON storage I/O boundary.
  return Number.isFinite(value as number)
}

export function getSelectionAnimationPreference(): SelectionAnimationPreference {
  try {
    const stored = localStorage.getItem(PREF_KEY) ?? localStorage.getItem(PREF_KEY_V1)
    if (stored && VALID_PREFERENCES.has(stored)) {
      // SAFETY: `stored` is validated against the complete preference literal set.
      return stored as SelectionAnimationPreference
    }
  } catch {
    // Storage unavailable; fall back to default.
  }
  return 'auto'
}

// Back-compat name used by earlier PR code.
export const readSelectionAnimationPreference = getSelectionAnimationPreference

export function getSelectionAnimationUnlock(): SelectionAnimationUnlockContext | null {
  try {
    const raw = localStorage.getItem(UNLOCK_KEY)
    if (raw) {
      // SAFETY: JSON.parse returns an untyped storage value; fields are validated below.
      const parsed = JSON.parse(raw) as Partial<SelectionAnimationUnlockContext>
      if (
        isFiniteNumber(parsed.completedReads) &&
        isFiniteNumber(parsed.distinctSeriesRead) &&
        isFiniteNumber(parsed.completedRollCount)
      ) {
        return {
          completedReads: parsed.completedReads,
          distinctSeriesRead: parsed.distinctSeriesRead,
          completedRollCount: parsed.completedRollCount,
        }
      }
    }
  } catch {
    // Fall through to preference-based stub.
  }

  // #8125 wires real history counts. Until then, honor an explicit longbox,
  // deck, or grid preference so implemented animations can be selected and audited.
  try {
    const preference = localStorage.getItem(PREF_KEY) ?? localStorage.getItem(PREF_KEY_V1)
    if (preference === 'longbox') {
      return { completedReads: 10, distinctSeriesRead: 0, completedRollCount: 0 }
    }
    if (preference === 'deck') {
      return { completedReads: 25, distinctSeriesRead: 3, completedRollCount: 0 }
    }
    if (preference === 'grid') {
      return { completedReads: 50, distinctSeriesRead: 7, completedRollCount: 0 }
    }
  } catch {
    // Storage unavailable.
  }
  return null
}

// Back-compat name used by earlier PR code.
export const readSelectionAnimationUnlock = getSelectionAnimationUnlock
