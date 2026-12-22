import { useEffect, useRef, useState } from 'react'
import type { RollPoolThread } from '../../types/roll'
import type { RatingThread } from './types'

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
  const [isActionSheetOpen, setIsActionSheetOpen] = useState(false)
  const [isDirectReadOpen, setIsDirectReadOpen] = useState(false)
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