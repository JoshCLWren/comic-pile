import { useCallback, useEffect, useRef, useState } from 'react'
import type { RollPoolThread } from '../../types/roll'
import type { RatingThread } from './types'

/**
 * Roll layers close one step at a time with browser Back (#7713).
 *
 * Opening the Candidates drawer, the candidate sheet, or the reader pushes one
 * same-URL history entry, so Back pops it and closes only the top layer without
 * reloading the page or losing scroll position. `openLayers` is the stack of
 * open layers; each `openLayer` push adds a history entry, and the `popstate`
 * listener pops the stack's top layer. Programmatic closes (x button, Escape
 * via a Modal, reader cancel) remove a layer from the stack without touching
 * history, so the next Back still closes the current top layer.
 */
type RollLayer = 'candidates' | 'sheet' | 'reader'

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
  /** Close a Roll layer without touching history. */
  closeLayer: (layer: RollLayer) => void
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

  // Stable across renders: they only touch the state setter and globals.
  const openLayer = useCallback((layer: RollLayer) => {
    setOpenLayers((prev) => {
      if (prev.includes(layer)) return prev
      const next = [...prev.filter((item) => item !== layer)]
      // The reader takes over the stage: it closes the drawer and sheet.
      if (layer === 'reader') next.length = 0
      next.push(layer)
      history.pushState({ openLayers: next }, '', window.location.href)
      return next
    })
  }, [])

  const closeLayer = useCallback((layer: RollLayer) => {
    setOpenLayers((prev) => prev.filter((item) => item !== layer))
  }, [])

  const setIsActionSheetOpen = useCallback((value: boolean) => {
    value ? openLayer('sheet') : closeLayer('sheet')
  }, [openLayer, closeLayer])

  const setIsDirectReadOpen = useCallback((value: boolean) => {
    value ? openLayer('reader') : closeLayer('reader')
  }, [openLayer, closeLayer])

  // Browser Back closes the top Roll layer instead of leaving the page while a
  // layer is open. Each open pushed a history entry, so Back fires popstate and
  // we pop the current top layer. When the stack is empty Back keeps its normal
  // meaning (leaving the page).
  useEffect(() => {
    const handlePopState = () => {
      setOpenLayers((prev) => {
        if (prev.length === 0) return prev
        return prev.slice(0, -1)
      })
    }
    window.addEventListener('popstate', handlePopState)
    return () => window.removeEventListener('popstate', handlePopState)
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