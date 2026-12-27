import type { ChangeEvent, FormEvent } from 'react'
import { useMemo, useState } from 'react'
import Modal from '../../../components/Modal'
import MigrationDialog from '../../../components/MigrationDialog'
import SimpleMigrationDialog from '../../../components/SimpleMigrationDialog'
import ShuffleQueueDialog from '../../QueuePage/ShuffleQueueDialog'
import { DICE_LADDER } from '../../../components/diceLadder'
import type { Thread, ThreadListItem } from '../../../types'
import type { RollPoolThread } from '../../../types/roll'
import type { RatingThread } from '../types'
import { buildManualPickerOptions } from '../manualPickerOptions'
import { ManualPickerSearch } from './ManualPickerSearch'
import { RollCandidateActionsModal } from './RollCandidateActionsModal'
import type { IssueCard } from '../../../services/issueCardsApi'

interface SetCurrentIssueModalProps {
  onSubmit: (issueNumber: string) => Promise<void>
  onClose: () => void
}

function SetCurrentIssueModal({ onSubmit, onClose }: SetCurrentIssueModalProps) {
  const [issueNumber, setIssueNumber] = useState('')
  const [isSubmitting, setIsSubmitting] = useState(false)
  const [error, setError] = useState('')

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (!issueNumber.trim()) return

    setIsSubmitting(true)
    setError('')
    try {
      await onSubmit(issueNumber.trim())
      onClose()
    } catch (err) {
      setError('Failed to set current issue. Please try again.')
      console.error('Set current issue failed:', err)
    } finally {
      setIsSubmitting(false)
    }
  }

  return (
    <form onSubmit={handleSubmit} className="space-y-4">
      <p className="text-xs text-[var(--theme-text-muted)]">
        Enter the issue number to set as the current/next issue. All earlier issues will be marked read.
      </p>
      <div className="space-y-2">
        <label className="text-sm font-medium text-[var(--theme-text-primary)]">
          Issue Number
        </label>
        <input
          type="text"
          value={issueNumber}
          onChange={(event: ChangeEvent<HTMLInputElement>) => setIssueNumber(event.target.value)}
          placeholder="e.g., 20"
          className="w-full rounded-xl px-3 py-2 text-sm form-control"
          required
          autoFocus
          disabled={isSubmitting}
        />
      </div>
      {error && <p className="text-xs text-[var(--theme-error)]">{error}</p>}
      <div className="flex gap-2 pt-2">
        <button
          type="button"
          onClick={onClose}
          disabled={isSubmitting}
          className="flex-1 py-3 rounded-lg border border-[var(--theme-border)] text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors disabled:opacity-60"
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={isSubmitting || !issueNumber.trim()}
          className="flex-1 py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] transition-colors disabled:opacity-60"
        >
          {isSubmitting ? 'Setting...' : 'Set Current Issue'}
        </button>
      </div>
    </form>
  )
}

interface RollModalsProps {
  showMigrationDialog: boolean
  threadToMigrate: RatingThread | null
  onMigrationComplete: (thread: Thread) => void
  onMigrationSkip: () => void
  onMigrationClose: () => void
  showSimpleMigration: boolean
  activeRatingThread: RatingThread | null
  onSimpleMigrationComplete: (issueNumber: string) => void
  onCloseSimpleMigration: () => void
  isOverrideOpen: boolean
  overrideThreads: ThreadListItem[] | null
  overrideThreadId: string
  onOverrideThreadIdChange: (value: string) => void
  overrideErrorMessage: string
  onSubmitOverride: (event: FormEvent<HTMLFormElement>) => void
  snoozedThreads: RollPoolThread[]
  onCloseOverride: () => void
  isDieModalOpen: boolean
  onCloseDieModal: () => void
  currentDie: number
  onSetDie: (die: number) => Promise<boolean> | boolean
  onResetDice: () => Promise<boolean> | boolean
  resetDicePending: boolean
  resetDiceError: string
  setDiePending: boolean
  isActionSheetOpen: boolean
  selectedThread: RollPoolThread | null
  /** Already-loaded card projections; the inspected candidate reuses its own row. */
  candidateCards?: readonly IssueCard[] | null
  /**
   * The reading session's pending thread. The native Roll offer acts on this
   * thread, so the action sheet's Snooze entry is only available for it.
   */
  pendingThreadId: number | null
  onCloseActionSheet: () => void
  /** Closes the full candidate inspection after an in-sheet action completes. */
  onActionDone: () => void
  onAction: (action: string) => void
  isSetCurrentIssueOpen: boolean
  onCloseSetCurrentIssue: () => void
  onSetCurrentIssue: (issueNumber: string) => Promise<void>
  isShuffleOpen: boolean
  onShuffleConfirm: () => void
  onShuffleCancel: () => void
  shufflePending: boolean
  /** Failure feedback rendered inside the open shuffle confirmation. */
  shuffleError?: string
  seriesCount: number | null
}

/**
 * Renders every retained Roll modal: migration, manual override, die
 * selection, and the thread action sheet. Pure presentation — all coordination
 * and mutation ownership lives in the page feature modules.
 */
export function RollModals({
  showMigrationDialog,
  threadToMigrate,
  onMigrationComplete,
  onMigrationSkip,
  onMigrationClose,
  showSimpleMigration,
  activeRatingThread,
  onSimpleMigrationComplete,
  onCloseSimpleMigration,
  isOverrideOpen,
  overrideThreads,
  overrideThreadId,
  onOverrideThreadIdChange,
  overrideErrorMessage,
  onSubmitOverride,
  snoozedThreads,
  onCloseOverride,
  isDieModalOpen,
  onCloseDieModal,
  currentDie,
  onSetDie,
  onResetDice,
  resetDicePending,
  resetDiceError,
  setDiePending,
  isActionSheetOpen,
  selectedThread,
  candidateCards = null,
  pendingThreadId,
  onCloseActionSheet,
  onActionDone,
  onAction,
  isSetCurrentIssueOpen,
  onCloseSetCurrentIssue,
  onSetCurrentIssue,
  isShuffleOpen,
  onShuffleConfirm,
  onShuffleCancel,
  shufflePending,
  shuffleError,
  seriesCount,
}: RollModalsProps) {
  // Issue #3704: same-named series need disambiguating progress detail in the
  // manual pick, and each eligible unique thread renders exactly once.
  const pickerOptions = useMemo(() => {
    // A manual choice is owner-scoped, not auto-Roll-eligibility-scoped. Do
    // not filter blocked, excluded or otherwise non-active owned series here.
    // Keep snoozed items in their own group for a single disambiguated choice.
    const byId = new Map((overrideThreads ?? []).map((thread) => [thread.id, thread]))
    const snoozedIds = new Set(snoozedThreads.map((thread) => thread.id))
    return buildManualPickerOptions({
      activeThreads: (overrideThreads ?? []).filter(
        (thread) => !snoozedIds.has(thread.id),
      ),
      snoozedThreads: snoozedThreads.map((thread) => ({
        ...thread,
        series_cover_image_url: byId.get(thread.id)?.series_cover_image_url ?? null,
      })),
    })
  }, [overrideThreads, snoozedThreads])
  return (
    <>
      {showMigrationDialog && threadToMigrate && (
        <MigrationDialog
          thread={threadToMigrate}
          onComplete={onMigrationComplete}
          onSkip={onMigrationSkip}
          onClose={onMigrationClose}
        />
      )}

      {showSimpleMigration && activeRatingThread && (
        <SimpleMigrationDialog
          threadTitle={activeRatingThread.title}
          onComplete={onSimpleMigrationComplete}
          onClose={onCloseSimpleMigration}
        />
      )}

      <Modal
        isOpen={isOverrideOpen}
        title="Pick manually"
        onClose={onCloseOverride}
      >
        <form className="space-y-4" onSubmit={onSubmitOverride}>
          <p className="text-xs text-[var(--theme-text-muted)]">
            Choose a series to read directly. This does not replace a pending Roll offer.
          </p>
          <div className="space-y-2">
            <label className="text-sm font-medium text-[var(--theme-text-primary)]">
              Series
            </label>
            <ManualPickerSearch
              activeOptions={pickerOptions.activeOptions}
              snoozedOptions={pickerOptions.snoozedOptions}
              value={overrideThreadId}
              onChange={onOverrideThreadIdChange}
            />
          </div>
          {overrideErrorMessage && <p className="text-xs text-[var(--theme-error)]">{overrideErrorMessage}</p>}
          <button
            type="submit"
            disabled={!overrideThreadId}
            className="w-full py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
          >
            Open issue card
          </button>
        </form>
      </Modal>

      <Modal isOpen={isDieModalOpen} title="Select Die" onClose={onCloseDieModal}>
        <p className="mb-3 text-xs text-[var(--theme-text-muted)]">
          The die is currently d{currentDie}. Choosing a die replaces it until the
          next rating, snooze, or Reset Dice.
        </p>
        <div className="grid grid-cols-3 gap-2">
          {DICE_LADDER.map((die) => (
            <button
              key={die}
              onClick={async () => {
                if (await onSetDie(die)) onCloseDieModal()
              }}
              disabled={setDiePending}
              className={`px-3 py-3 text-sm font-black rounded-lg border transition-colors ${
                die === currentDie
                  ? 'bg-[var(--theme-comic-accent)]/20 border-[var(--theme-comic-accent)] text-[var(--theme-comic-accent)]'
                  : 'bg-[var(--theme-bg-panel)] border-[var(--theme-border)] hover:bg-[var(--theme-bg-hover)]'
              }`}
            >
              d{die}
            </button>
          ))}
          <button
            onClick={async () => {
              if (await onResetDice()) onCloseDieModal()
            }}
            disabled={resetDicePending}
            data-testid="reset-dice"
            className="px-3 py-3 text-sm font-black rounded-lg border border-[var(--theme-border)] bg-[var(--theme-bg-panel)] transition-colors hover:bg-[var(--theme-bg-hover)]"
          >
            {resetDicePending ? 'Resetting…' : 'Reset Dice'}
          </button>
        </div>
        {resetDiceError ? (
          <p className="mt-3 text-xs font-bold text-[var(--theme-danger)]" role="alert">
            {resetDiceError}
          </p>
        ) : null}
      </Modal>

      <RollCandidateActionsModal
        isOpen={isActionSheetOpen}
        thread={selectedThread}
        candidateCards={candidateCards}
        pendingThreadId={pendingThreadId}
        snoozedThreads={snoozedThreads}
        onClose={onCloseActionSheet}
        onActionDone={onActionDone}
        onAction={onAction}
      />

      {isSetCurrentIssueOpen && selectedThread && (
        <Modal
          isOpen={isSetCurrentIssueOpen}
          title={`Set Current Issue: ${selectedThread.title}`}
          onClose={onCloseSetCurrentIssue}
        >
          <SetCurrentIssueModal
            onSubmit={onSetCurrentIssue}
            onClose={onCloseSetCurrentIssue}
          />
        </Modal>
      )}

      {isShuffleOpen && (
        <ShuffleQueueDialog
          isOpen={isShuffleOpen}
          seriesCount={seriesCount}
          isPending={shufflePending}
          error={shuffleError}
          onConfirm={onShuffleConfirm}
          onCancel={onShuffleCancel}
        />
      )}
    </>
  )
}
