import { useRef, useState } from 'react'
import type { RollBootstrapThread } from '../../types/rollBootstrap'
import type { RatingThread } from './types'

/** Exact owned target of a manual Read Now session (never a rolled offer). */
export interface ManualDirectReadTarget {
  /** Owner-scoped series whose issue was chosen. */
  threadId: number
  /** Canonical issue id resolved for this session; null means unresolved. */
  issueId: number | null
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
  selectedThread: RollBootstrapThread | null
  isActionSheetOpen: boolean
  /** Manual Read Now target; null on every rolled or idle Roll session. */
  manualDirectRead: ManualDirectReadTarget | null
  activeRatingThread: RatingThread | null
  showMigrationDialog: boolean
  threadToMigrate: RatingThread | null
  showSimpleMigration: boolean
  isRatingView: boolean
  isShuffleOpen: boolean
  /** Failure feedback rendered inside the open shuffle confirmation. */
  shuffleError: string
  rating: number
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
  setSelectedThread: (value: RollBootstrapThread | null) => void
  setIsActionSheetOpen: (value: boolean) => void
  setManualDirectRead: (value: ManualDirectReadTarget | null) => void
  setActiveRatingThread: (value: RatingThread | null) => void
  setShowMigrationDialog: (value: boolean) => void
  setThreadToMigrate: (value: RatingThread | null) => void
  setShowSimpleMigration: (value: boolean) => void
  setIsRatingView: (value: boolean) => void
  setIsShuffleOpen: (value: boolean) => void
  setShuffleError: (value: string) => void
  setRating: (value: number) => void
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
  const [selectedThread, setSelectedThread] = useState<RollBootstrapThread | null>(null)
  const [isActionSheetOpen, setIsActionSheetOpen] = useState(false)
  const [manualDirectRead, setManualDirectRead] = useState<ManualDirectReadTarget | null>(null)
  const [activeRatingThread, setActiveRatingThread] = useState<RatingThread | null>(null)
  const [showMigrationDialog, setShowMigrationDialog] = useState(false)
  const [threadToMigrate, setThreadToMigrate] = useState<RatingThread | null>(null)
  const [showSimpleMigration, setShowSimpleMigration] = useState(false)
  const [isRatingView, setIsRatingView] = useState(false)
  const [isShuffleOpen, setIsShuffleOpen] = useState(false)
  const [shuffleError, setShuffleError] = useState('')
  const [rating, setRating] = useState(4.0)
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
    manualDirectRead,
    setManualDirectRead,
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