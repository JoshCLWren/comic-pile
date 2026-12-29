import type { SelectionAnimationPreference, SelectionAnimationUnlockContext } from './index'

export function getSelectionAnimationPreference(): SelectionAnimationPreference {
  const stored = localStorage.getItem('selectionAnimationPreference')
  if (stored === 'auto' || stored === 'die' || stored === 'wheel' || stored === 'longbox' || stored === 'deck' || stored === 'grid') {
    return stored
  }
  return 'auto'
}

export function getSelectionAnimationUnlock(): SelectionAnimationUnlockContext | null {
  const preference = localStorage.getItem('selectionAnimationPreference')
  // #8125 wires real history counts. Until then, honor an explicit longbox
  // preference so the implemented animation can be selected and audited.
  if (preference === 'longbox') {
    return { completedReads: 10, distinctSeriesRead: 0, completedRollCount: 0 }
  }
  return null
}
