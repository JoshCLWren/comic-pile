import { useCallback, useEffect, useRef, useState } from 'react'
import type { RollPoolThread } from '../../types/roll'
import type { RatingThread } from './types'

/**
 * Roll layers close one step at a time with browser Back (#7713).
 *
 * Opening the Candidates drawer, the candidate sheet, or the reader pushes one
 * same-URL history entry per layer. The history entry's `rollLayers` state is
 * the source of truth, so Back and Forward restore the exact layer stack and a
 * programmatic close (close button, Escape, tap outside, reader cancel) pops its
 * entry instead of leaving a dead Back press. Opening the reader clears the
 * drawer and sheet from the stack, and collapses their entries before pushing
 * the reader entry so Back returns directly to Roll.
 */
type RollLayer = 'candidates' | 'sheet' | 'reader'

interface RollHistoryState {
  rollLayers?: RollLayer[]
}

export interface CloseLayerOptions {
  /**
   * Runs once the close has settled in browser history. A caller that changes
   * the page right after closing must navigate from here, after the traversal,
   * so a queued Back can never undo the new route.
   */
  onClosed?: () => void
  /**
   * When closing the sheet after an action completes, also close the
   * candidates drawer underneath so its backdrop does not block the page.
   * Dismiss gestures (Back, Escape, x, tap outside) leave this unset.
   */
  closeCandidates?: boolean
}

function layersFromHistoryState(state: RollHistoryState | null): RollLayer[] {
  return state?.rollLayers ?? []
}

function historyStateWithLayers(
  state: RollHistoryState | null,
  layers: RollLayer[],
): RollHistoryState {
  return { ...(state ?? {}), rollLayers: layers }
}

export interface RollPageState {
  isRolling: boolean
  rolledResult: number | null
  selectedThreadId: number | null
  isOverrideOpen: boolean
  overrideThreadId: string
  overrideErrorMessage: string
  snoozedExpanded: boolean
  isDieModalOpen: boolean
  isSetCurrentIssueOpen: boolean
  selectedThread: RollPoolThread | null
  isActionSheetOpen: boolean
  isDirectReadOpen: boolean
  /** Stack of open Roll layers (bottom = first opened, top = most recent). */
  openLayers: RollLayer[]
  activeRatingThread: RatingThread | null
  showMigrationDialog: boolean
  threadToMigrate: RatingThread | null
  showSimpleMigration: boolean
  isRatingView: boolean
  isShuffleOpen: boolean
  /** Failure feedback rendered inside the open shuffle confirmation. */
  shuffleError: string
  /** The reader's pick for the open rating session; null until they choose one. */
  rating: number | null
  errorMessage: string
  suppressPendingAutoOpenRef: React.MutableRefObject<boolean>
  rollIntervalRef: React.MutableRefObject<ReturnType<typeof setInterval> | null>
  rollTimeoutRef: React.MutableRefObject<ReturnType<typeof setTimeout> | null>
}

export interface RollPageStateSetters {
  setIsRolling: (value: boolean) => void
  setRolledResult: (value: number | null) => void
  setSelectedThreadId: (value: number | null) => void
  setIsOverrideOpen: (value: boolean) => void
  setOverrideThreadId: (value: string) => void
  setOverrideErrorMessage: (value: string) => void
  setSnoozedExpanded: (value: boolean) => void
  setIsDieModalOpen: (value: boolean) => void
  setIsSetCurrentIssueOpen: (value: boolean) => void
  setSelectedThread: (value: RollPoolThread | null) => void
  setIsActionSheetOpen: (value: boolean) => void
  setIsDirectReadOpen: (value: boolean) => void
  /** Open a Roll layer, pushing one same-URL history entry. */
  openLayer: (layer: RollLayer) => void
  /** Close a Roll layer, keeping browser history in sync with the stack. */
  closeLayer: (layer: RollLayer, options?: CloseLayerOptions) => void
  setActiveRatingThread: (value: RatingThread | null) => void
  setShowMigrationDialog: (value: boolean) => void
  setThreadToMigrate: (value: RatingThread | null) => void
  setShowSimpleMigration: (value: boolean) => void
  setIsRatingView: (value: boolean) => void
  setIsShuffleOpen: (value: boolean) => void
  setShuffleError: (value: string) => void
  setRating: (value: number | null) => void
  setErrorMessage: (value: string) => void
}

export function useRollPageState(): RollPageState & RollPageStateSetters {
  const [isRolling, setIsRolling] = useState(false)
  const [rolledResult, setRolledResult] = useState<number | null>(null)
  const [selectedThreadId, setSelectedThreadId] = useState<number | null>(null)
  const [isOverrideOpen, setIsOverrideOpen] = useState(false)
  const [overrideThreadId, setOverrideThreadId] = useState('')
  const [overrideErrorMessage, setOverrideErrorMessage] = useState('')
  const [snoozedExpanded, setSnoozedExpanded] = useState(false)
  const [isDieModalOpen, setIsDieModalOpen] = useState(false)
  const [isSetCurrentIssueOpen, setIsSetCurrentIssueOpen] = useState(false)
  const [selectedThread, setSelectedThread] = useState<RollPoolThread | null>(null)
  const [openLayers, setOpenLayers] = useState<RollLayer[]>([])
  const [activeRatingThread, setActiveRatingThread] = useState<RatingThread | null>(null)
  const [showMigrationDialog, setShowMigrationDialog] = useState(false)
  const [threadToMigrate, setThreadToMigrate] = useState<RatingThread | null>(null)
  const [showSimpleMigration, setShowSimpleMigration] = useState(false)
  const [isRatingView, setIsRatingView] = useState(false)
  const [isShuffleOpen, setIsShuffleOpen] = useState(false)
  const [shuffleError, setShuffleError] = useState('')
  const [rating, setRating] = useState<number | null>(null)
  const [errorMessage, setErrorMessage] = useState('')

  const suppressPendingAutoOpenRef = useRef(false)
  const rollIntervalRef = useRef<ReturnType<typeof setInterval> | null>(null)
  const rollTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  // Derived: each layer's open state is whether its name sits on the stack.
  const isActionSheetOpen = openLayers.includes('sheet')
  const isDirectReadOpen = openLayers.includes('reader')

  // The stack mirrored in the latest render. History callbacks are stable and
  // coordinate through refs so a close followed immediately by an open (for
  // example "Read in the reader" closes the sheet then opens the reader) never
  // races two history traversals.
  const layersRef = useRef<RollLayer[]>([])
  const busyRef = useRef(false)
  const pendingPushRef = useRef<RollLayer[] | null>(null)
  const resetTargetRef = useRef<RollLayer[] | null>(null)
  const afterCloseRef = useRef<(() => void) | null>(null)

  const syncLayers = useCallback((next: RollLayer[]) => {
    layersRef.current = next
    setOpenLayers(next)
  }, [])

  const pushLayers = useCallback((layers: RollLayer[]) => {
    window.history.pushState(
      historyStateWithLayers(window.history.state, layers),
      '',
      window.location.href,
    )
  }, [])

  const openLayer = useCallback((layer: RollLayer) => {
    const prev = layersRef.current
    if (prev.includes(layer)) return

    if (layer === 'reader') {
      // The reader takes over the stage: it closes the drawer and sheet and
      // collapses their history entries before pushing its own.
      const staleDepth = prev.length
      const next: RollLayer[] = ['reader']
      syncLayers(next)
      if (staleDepth === 0) {
        if (busyRef.current) pendingPushRef.current = next
        else pushLayers(next)
        return
      }
      resetTargetRef.current = next
      if (!busyRef.current) {
        busyRef.current = true
        window.history.go(-staleDepth)
      }
      return
    }

    const next = [...prev, layer]
    syncLayers(next)
    if (busyRef.current) pendingPushRef.current = next
    else pushLayers(next)
  }, [pushLayers, syncLayers])

  const closeLayer = useCallback((layer: RollLayer, options?: CloseLayerOptions) => {
    const afterClose = options?.onClosed
    const prev = layersRef.current
    if (!prev.includes(layer)) {
      afterClose?.()
      return
    }
    const shouldCloseCandidates = layer === 'sheet' && options?.closeCandidates === true
    const next = prev.filter((item) => item !== layer && !(shouldCloseCandidates && item === 'candidates'))
    syncLayers(next)
    if (afterClose) afterCloseRef.current = afterClose

    if (busyRef.current) {
      // A traversal is already in flight; collapse to the desired stack when
      // it lands instead of issuing a second conflicting traversal.
      resetTargetRef.current = next
      return
    }

    if (prev[prev.length - 1] === layer && next.length === prev.length - 1) {
      // Closing only the top layer pops its history entry, so the next Back
      // keeps its ordinary meaning instead of consuming a dead entry.
      busyRef.current = true
      window.history.back()
      return
    }

    // Closing a lower layer, or collapsing multiple layers at once, has no
    // matching earlier entry: collapse to the base entry and push the
    // remaining stack.
    resetTargetRef.current = next
    busyRef.current = true
    window.history.go(-prev.length)
  }, [syncLayers])

  const setIsActionSheetOpen = useCallback((value: boolean) => {
    value ? openLayer('sheet') : closeLayer('sheet')
  }, [openLayer, closeLayer])

  const setIsDirectReadOpen = useCallback((value: boolean) => {
    value ? openLayer('reader') : closeLayer('reader')
  }, [openLayer, closeLayer])

  // Browser Back/Forward restore the layer stack stored on the history entry.
  // Our own traversal may need to skip stale entries (reader reset, lower
  // layer close) before pushing the desired stack.
  useEffect(() => {
    const handlePopState = (event: PopStateEvent) => {
      const landed = layersFromHistoryState(event.state)

      if (resetTargetRef.current != null) {
        if (landed.length > 0) {
          busyRef.current = true
          window.history.go(-landed.length)
          return
        }
        // An open queued while this traversal was in flight (the read handoff
        // closes the sheet and drawer, then opens the reader) is newer than the
        // close's target, so it wins once the base entry lands.
        const target = pendingPushRef.current ?? resetTargetRef.current
        pendingPushRef.current = null
        resetTargetRef.current = null
        busyRef.current = false
        syncLayers(target)
        if (target.length > 0) {
          window.history.pushState(
            historyStateWithLayers(event.state, target),
            '',
            window.location.href,
          )
        }
        const afterClose = afterCloseRef.current
        afterCloseRef.current = null
        afterClose?.()
        return
      }

      busyRef.current = false
      if (pendingPushRef.current != null) {
        const target = pendingPushRef.current
        pendingPushRef.current = null
        syncLayers(target)
        window.history.pushState(
          historyStateWithLayers(event.state, target),
          '',
          window.location.href,
        )
        const afterClose = afterCloseRef.current
        afterCloseRef.current = null
        afterClose?.()
        return
      }
      syncLayers(landed)
      const afterClose = afterCloseRef.current
      afterCloseRef.current = null
      afterClose?.()
    }
    window.addEventListener('popstate', handlePopState)
    return () => window.removeEventListener('popstate', handlePopState)
  }, [syncLayers])

  // A fresh mount renders no layers, so clear any layer stack left on the
  // current entry by a previous page instance.
  useEffect(() => {
    if (layersFromHistoryState(window.history.state).length > 0) {
      window.history.replaceState(
        historyStateWithLayers(window.history.state, []),
        '',
        window.location.href,
      )
    }
  }, [])

  // Escape closes only the top layer. Modals handle their own Escape when they
  // are topmost; the reader is not a Modal, so close it here when it is open.
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return
      if (!openLayers.includes('reader')) return
      closeLayer('reader')
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [openLayers, closeLayer])

  return {
    isRolling,
    setIsRolling,
    rolledResult,
    setRolledResult,
    selectedThreadId,
    setSelectedThreadId,
    isOverrideOpen,
    setIsOverrideOpen,
    overrideThreadId,
    setOverrideThreadId,
    overrideErrorMessage,
    setOverrideErrorMessage,
    snoozedExpanded,
    setSnoozedExpanded,
    isDieModalOpen,
    setIsDieModalOpen,
    isSetCurrentIssueOpen,
    setIsSetCurrentIssueOpen,
    selectedThread,
    setSelectedThread,
    isActionSheetOpen,
    setIsActionSheetOpen,
    isDirectReadOpen,
    setIsDirectReadOpen,
    openLayer,
    closeLayer,
    openLayers,
    activeRatingThread,
    setActiveRatingThread,
    showMigrationDialog,
    setShowMigrationDialog,
    threadToMigrate,
    setThreadToMigrate,
    showSimpleMigration,
    setShowSimpleMigration,
    isRatingView,
    setIsRatingView,
    isShuffleOpen,
    setIsShuffleOpen,
    shuffleError,
    setShuffleError,
    rating,
    setRating,
    errorMessage,
    setErrorMessage,
    suppressPendingAutoOpenRef,
    rollIntervalRef,
    rollTimeoutRef,
  }
}