import { createContext, useEffect, useMemo, useState, useSyncExternalStore } from 'react'
import { matchesMediaQuery, subscribeMediaQuery } from '../utils/mediaQuery'
import type { AmbientCoverReference } from '../components/AmbientCoverCanvas'

export const FreezeAmbientFade = createContext<"paused" | "still" | "playing">("still")

const motion = '(prefers-reduced-motion: reduce)'
const reduced = () => matchesMediaQuery(motion)
const subscribe = (notify: () => void) => subscribeMediaQuery(motion, notify)

interface Tour {
  order: AmbientCoverReference[]
  offset: number
  demand: number
}

const start: Tour = { order: [], offset: 0, demand: 0 }

// Keep a bounded deck: the visible prefix stays in place, untouched new
// references come next, and displaced covers return only after exhaustion.
export function useAmbientRotation(pool: AmbientCoverReference[], count: number,
  active: boolean, canPage: boolean) {
  const [tour, setTour] = useState(start)
  const reduce = useSyncExternalStore(subscribe, reduced, () => true)
  const rotating = active && !reduce
  const deck = useMemo(() => {
    const available = new Set(pool.map(item => item.coverUrl))
    const visible = tour.order.slice(0, count).map(item =>
      available.delete(item.coverUrl) ? item : null)
    const used = tour.order.slice(count).filter(item => available.delete(item.coverUrl))
    const reserve = [...pool.filter(item => available.has(item.coverUrl)), ...used]
    // Backfill the failed slot itself, never shift all its neighbors.
    const repaired = visible.map(item => item ?? reserve.shift()).filter(item => item !== undefined)
    return [...repaired, ...reserve]
  }, [count, pool, tour])
  const batch = Math.min(3, Math.floor(count / 2))
  const need = rotating && canPage ? tour.demand : 0

  useEffect(() => {
    if (!rotating || !batch || deck.length < count || (!canPage && deck.length === count)) return
    if (canPage && tour.demand > pool.length) return
    const timer = window.setTimeout(() => {
      if (document.hidden || reduced()) return
      if (canPage && !tour.demand) {
        setTour({ ...tour, order: deck, demand: pool.length + batch })
        return
      }
      const next = deck.slice()
      const replacements = next.splice(count, batch)
      for (const [index, cover] of replacements.entries()) {
        const slot = (tour.offset + Math.floor(index * count / batch)) % count
        next.push(next[slot])
        next[slot] = cover
      }
      setTour({ order: next, offset: (tour.offset + 1) % count, demand: 0 })
    }, tour.demand ? 0 : 12000)
    return () => window.clearTimeout(timer)
  }, [batch, canPage, count, deck, pool.length, rotating, tour])

  return { covers: deck.slice(0, count), need, rotating }
}
