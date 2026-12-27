import { useCallback, useEffect, useRef } from 'react'
import { useLocation, useNavigationType } from 'react-router-dom'
import { isNumber, isObject, isString, type JsonValue } from '../utils/runtimeChecks'
import {
  beginRouteRestore,
  restoreRouteScrollPosition,
  waitForLayoutSettled,
} from '../scroll/scrollCoordinator'
import { readAppScrollOffset } from '../scroll/appScrollElement'

const SESSION_STORAGE_KEY = 'comic-pile:scroll-positions'
export const QUEUE_FOCUS_STORAGE_KEY = 'comic-pile:queue-focus-thread'
const MAX_SAVED_ANCHORS = 8
const ANCHOR_SELECTOR = '[data-scroll-anchor]'

interface ScrollAnchor {
  id: string
  top: number
}

interface ScrollSnapshot {
  y: number
  anchors: ScrollAnchor[]
}

type StoredPosition = ScrollSnapshot | number
type ScrollPositions = Record<string, StoredPosition>

function decodeAnchors(value: JsonValue): ScrollAnchor[] {
  if (!Array.isArray(value)) return []
  const anchors: ScrollAnchor[] = []
  for (const entry of value) {
    if (!isObject(entry)) continue
    const id = entry.id
    const top = entry.top
    if (!isString(id) || !isNumber(top)) continue
    anchors.push({ id, top })
  }
  return anchors
}

function decodeStoredPosition(value: JsonValue): StoredPosition | null {
  if (isNumber(value)) return value
  if (!isObject(value)) return null
  const y = value.y
  if (!isNumber(y)) return null
  return { y, anchors: decodeAnchors(value.anchors) }
}

/** Parse the persisted boundary value into validated per-path positions. */
function decodeScrollPositions(value: JsonValue) {
  if (!isObject(value)) return {}
  const store: ScrollPositions = {}
  for (const [path, entry] of Object.entries(value)) {
    const position = decodeStoredPosition(entry)
    if (position !== null) {
      store[path] = position
    }
  }
  return store
}

function readStore(): ScrollPositions {
  if (typeof sessionStorage === 'undefined') {
    return {}
  }
  try {
    const raw = sessionStorage.getItem(SESSION_STORAGE_KEY)
    return raw ? decodeScrollPositions(JSON.parse(raw)) : {}
  } catch {
    return {}
  }
}

function normalizePosition(value: StoredPosition | undefined): ScrollSnapshot {
  if (isNumber(value)) {
    return { y: value, anchors: [] }
  }
  // readStore already decoded the persisted boundary into a typed snapshot.
  return isObject(value) ? value : { y: 0, anchors: [] }
}

/**
 * Capture the stable Queue/series anchors currently rendered near the viewport.
 * The saved `top` is relative to the viewport, so restoration can place the
 * same anchor at the same visual offset after the page re-renders.
 */
function captureAnchors(): ScrollAnchor[] {
  if (typeof document === 'undefined') return []
  return Array.from(document.querySelectorAll(ANCHOR_SELECTOR))
    .map((element) => ({
      id: element.getAttribute('data-scroll-anchor') ?? '',
      top: element.getBoundingClientRect().top,
    }))
    .filter((anchor) => anchor.id !== '')
    .sort((left, right) => left.top - right.top)
    .slice(0, MAX_SAVED_ANCHORS)
}

/**
 * Resolve the nearest still-rendered saved anchor to a window offset.
 *
 * Anchors are ordered from the viewport top downward. When a repaired item
 * disappears, the next surviving anchor keeps the reader at the nearest
 * following result instead of jumping to the page top. A null result means no
 * saved anchor is rendered yet, so the caller falls back to the saved offset.
 */
function resolveAnchorTarget(snapshot: ScrollSnapshot): number | null {
  if (typeof document === 'undefined' || typeof window === 'undefined') return null
  for (const anchor of snapshot.anchors) {
    if (!anchor.id) continue
    const element = document.querySelector(
      `[data-scroll-anchor="${anchor.id.replaceAll('"', '\\"')}"]`,
    )
    if (element == null) continue
    const rect = element.getBoundingClientRect()
    return Math.max(0, readAppScrollOffset() + rect.top - anchor.top)
  }
  return null
}

/**
 * Resolve where a saved position should place the viewport.
 *
 * A still-rendered anchor wins over the raw offset so a repaired Queue row
 * disappearing above the fold cannot shift the reader to a different comic.
 * The saved offset remains the fallback when no anchor has rendered yet.
 */
function resolveRestoreTarget(saved: StoredPosition | undefined): number {
  const snapshot = normalizePosition(saved)
  return resolveAnchorTarget(snapshot) ?? snapshot.y
}

function writeStore(store: ScrollPositions): void {
  if (typeof sessionStorage === 'undefined') {
    return
  }
  try {
    sessionStorage.setItem(SESSION_STORAGE_KEY, JSON.stringify(store))
  } catch {
    // Storage may be unavailable (private mode); restoration is best-effort.
  }
}

/**
 * Keep the user on the same part of the screen they left.
 *
 * Restores window scroll on back/forward navigation and when returning to a
 * backgrounded or reloaded screen, and scrolls to the top when opening a new
 * screen. Positions are tracked per pathname so a return to the app lands the
 * user exactly where they were instead of at the top of the page.
 *
 * Scroll ownership (#2582): this hook is the sole owner of route/resume
 * restoration. All viewport writes flow through the shared scroll
 * coordinator (`restoreRouteScrollPosition`), restoration settles against an
 * explicit layout-readiness contract (`waitForLayoutSettled`) rather than a
 * guessed delay, and feature semantic scrolling defers while a restore is
 * actively settling.
 */
export function useScrollRestoration(): void {
  const location = useLocation()
  const navType = useNavigationType()
  const currentKey = location.key || 'default'
  const pathname = location.pathname
  const saveScheduled = useRef(false)
  const previousPathname = useRef<string | null>(null)

  const saveCurrentScroll = useCallback(() => {
    if (typeof window === 'undefined') {
      return
    }
    const store = readStore()
    store[pathname] = { y: readAppScrollOffset(), anchors: captureAnchors() }
    writeStore(store)
  }, [pathname])

  // Capture the live scroll position for the active screen.
  useEffect(() => {
    if (typeof window === 'undefined') {
      return
    }
    const handleScroll = () => {
      if (saveScheduled.current) {
        return
      }
      saveScheduled.current = true
      if ('requestAnimationFrame' in window) {
        window.requestAnimationFrame(() => {
          saveScheduled.current = false
          saveCurrentScroll()
        })
      } else {
        saveScheduled.current = false
        saveCurrentScroll()
      }
    }
    const handleHide = () => saveCurrentScroll()
    const handleVisibility = () => {
      if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
        saveCurrentScroll()
      }
    }
    if (typeof window !== 'undefined') {
      window.addEventListener('scroll', handleScroll, { passive: true })
      window.addEventListener('pagehide', handleHide)
    }
    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', handleVisibility)
    }
    return () => {
      if (typeof window !== 'undefined') {
        window.removeEventListener('scroll', handleScroll)
        window.removeEventListener('pagehide', handleHide)
      }
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', handleVisibility)
      }
    }
  }, [saveCurrentScroll])

  // Restore on navigation (including the initial load / reload).
  // The target is applied immediately, then re-applied while deferred layout
  // is still shifting: late renders can grow the scrollable area and unclamp
  // a restore that the browser clamped on the first pass. The settle loop is
  // an explicit readiness contract (stable layout frames) — never a fixed
  // timeout. A user-driven gesture (wheel / touch / keys) ends the watch so
  // restoration never fights an intentional scroll.
  useEffect(() => {
    if (typeof window === 'undefined') {
      return
    }
    const cameFromThread = previousPathname.current?.startsWith('/thread/') ?? false
    previousPathname.current = pathname
    // Back/forward and an in-app return from a thread restore the prior position;
    // other new screens start at the top.
    const saved = readStore()[pathname]
    // Resolve on every pass, not just once: deferred Queue rows are not in the
    // DOM at mount, so an anchor can appear only after the first restore. A
    // target frozen at the raw offset would be re-applied even after a repaired
    // row disappears, skipping the nearest surviving anchor.
    const shouldRestoreQueueReturn = pathname === '/queue' && cameFromThread
    const shouldRestore = navType === 'POP' || shouldRestoreQueueReturn
    const resolveTarget = () => (shouldRestore ? resolveRestoreTarget(saved) : 0)
    let focusRestored = false
    const restoreQueueFocus = () => {
      if (!shouldRestore || focusRestored || pathname !== '/queue') return
      let threadId: string | null = null
      try {
        threadId = sessionStorage.getItem(QUEUE_FOCUS_STORAGE_KEY)
      } catch {
        return
      }
      if (!threadId) return
      const title = document.querySelector<HTMLElement>(`[data-queue-thread-title="${threadId}"]`)
      if (!title) return
      title.focus({ preventScroll: true })
      focusRestored = true
    }
    const endRestore = beginRouteRestore()
    let cancelled = false
    let userMoved = false
    const markUserMoved = () => {
      userMoved = true
    }

    const applyRestore = () => {
      if (typeof document !== 'undefined' && document.visibilityState !== 'visible') {
        return
      }
      restoreRouteScrollPosition(resolveTarget())
      restoreQueueFocus()
    }

    if (!('requestAnimationFrame' in window)) {
      applyRestore()
      endRestore()
      return endRestore
    }
    const raf = window.requestAnimationFrame(() => {
      if (cancelled) {
        return
      }
      applyRestore()
      void waitForLayoutSettled({
        isCancelled: () => cancelled || userMoved,
        needsReapply: () =>
          !userMoved &&
          !cancelled &&
          typeof window !== 'undefined' &&
          readAppScrollOffset() !== resolveTarget(),
        reapply: applyRestore,
      }).then(() => {
        endRestore()
      })
    })
    if (typeof window !== 'undefined') {
      window.addEventListener('wheel', markUserMoved, { passive: true })
      window.addEventListener('touchmove', markUserMoved, { passive: true })
      window.addEventListener('keydown', markUserMoved)
    }
    return () => {
      cancelled = true
      if ('cancelAnimationFrame' in window) {
        window.cancelAnimationFrame(raf)
      }
      if (typeof window !== 'undefined') {
        window.removeEventListener('wheel', markUserMoved)
        window.removeEventListener('touchmove', markUserMoved)
        window.removeEventListener('keydown', markUserMoved)
      }
      endRestore()
    }
  }, [currentKey, navType, pathname])

  // Restore immediately when returning to a backgrounded or restored tab.
  // Owned by the same restoration contract: the viewport write flows through
  // the coordinator so resume recovery (data-only) can never race it.
  useEffect(() => {
    if (typeof window === 'undefined') {
      return
    }
    const handleVisible = () => {
      if (typeof document !== 'undefined' && document.visibilityState !== 'visible') {
        return
      }
      if (typeof window === 'undefined') {
        return
      }
      const saved = readStore()[pathname]
      const endRestore = beginRouteRestore()
      restoreRouteScrollPosition(resolveRestoreTarget(saved))
      endRestore()
    }
    const handlePageShow = (event: PageTransitionEvent) => {
      if (event.persisted) {
        handleVisible()
      }
    }
    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', handleVisible)
    }
    window.addEventListener('pageshow', handlePageShow)
    return () => {
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', handleVisible)
      }
      if (typeof window !== 'undefined') {
        window.removeEventListener('pageshow', handlePageShow)
      }
    }
  }, [pathname])
}
