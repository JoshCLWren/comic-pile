import type { ChangeEvent, FormEvent, KeyboardEvent } from 'react'
import { useEffect, useRef, useState } from 'react'
import Modal from '../../components/Modal'
import PositionSlider from '../../components/PositionSlider'
import DependencyBuilder from '../../components/DependencyBuilder'
import MigrationDialog from '../../components/MigrationDialog'
import AddSeriesFromComicVineDialog from '../../components/AddSeriesFromComicVineDialog'
import { IssueToggleList, type IssueToggleListHandle } from './IssueToggleList'
import { FormatSelect } from './FormatSelect'
import { PotentialDuplicateAdvisory } from './PotentialDuplicateAdvisory'
import { usePotentialDuplicates } from '../../hooks/usePotentialDuplicates'
import { getManualCreatorCreditList } from '../../types'
import type { Thread, ThreadListItem } from '../../types'
import { DEFAULT_CREATE_STATE } from './types'
import type { QueueFormState, ManualCreatorCredit } from './types'
import type { ParsedTokenBreakdown } from '../../utils/issueParser'

const CREATOR_ROLE_OPTIONS = [
  'Writer',
  'Artist',
  'Colorist',
  'Letterer',
  'Cover Artist',
  'Editor',
  'Inker',
  'Penciller',
] as const

export function CreatorInput({
  creators,
  onChange,
  label = 'Creators (optional)',
}: {
  creators: ManualCreatorCredit[]
  onChange: (next: ManualCreatorCredit[]) => void
  label?: string
}) {
  const [editingIndex, setEditingIndex] = useState<number | null>(null)
  const [editName, setEditName] = useState('')
  const [editRoles, setEditRoles] = useState<string[]>([])

  const handleAdd = () => {
    onChange([...creators, { name: '', roles: [] }])
  }

  const handleRemove = (index: number) => {
    onChange(creators.filter((_, i) => i !== index))
  }

  const handleStartEdit = (index: number, creator: ManualCreatorCredit) => {
    setEditingIndex(index)
    setEditName(creator.name)
    setEditRoles(creator.roles)
  }

  const handleSaveEdit = (index: number) => {
    const next = [...creators]
    next[index] = { name: editName.trim(), roles: editRoles }
    onChange(next)
    setEditingIndex(null)
    setEditName('')
    setEditRoles([])
  }

  const handleCancelEdit = () => {
    setEditingIndex(null)
    setEditName('')
    setEditRoles([])
  }

  const handleRoleToggle = (role: string) => {
    setEditRoles((prev) =>
      prev.includes(role) ? prev.filter((r) => r !== role) : [...prev, role]
    )
  }

  const handleCustomRole = (input: HTMLInputElement) => {
    const value = input.value.trim()
    if (value && !editRoles.includes(value)) {
      setEditRoles((prev) => [...prev, value])
    }
    input.value = ''
  }

  return (
    <div className="space-y-2">
      <label className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">
        {label}
      </label>
      {creators.map((creator, index) => (
        <div key={index} className="flex items-center gap-2 p-2 rounded-lg border" style={{ borderColor: 'var(--theme-border)', backgroundColor: 'var(--theme-bg-panel)' }}>
          {editingIndex === index ? (
            <>
              <input
                type="text"
                value={editName}
                onChange={(e) => setEditName(e.target.value)}
                onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => {
                  if (e.key === 'Enter') {
                    e.preventDefault()
                    handleSaveEdit(index)
                  }
                }}
                placeholder="Creator name"
                className="flex-1 min-w-0 rounded-xl px-3 py-2 text-sm form-control"
                autoFocus
              />
              <div className="flex flex-wrap items-center gap-1">
                {CREATOR_ROLE_OPTIONS.map((role) => (
                  <button
                    key={role}
                    type="button"
                    onClick={() => handleRoleToggle(role)}
                    className={`text-xs px-2 py-1 rounded-full transition-colors ${
                      editRoles.includes(role)
                        ? 'bg-[var(--theme-primary-action)] text-[var(--theme-primary-action-text)]'
                        : 'bg-[var(--theme-bg-hover)] text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]/80'
                    }`}
                  >
                    {role}
                  </button>
                ))}
                <input
                  type="text"
                  placeholder="Custom role..."
                  onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => {
                    if (e.key === 'Enter') {
                      e.preventDefault()
                      handleCustomRole(e.currentTarget)
                    }
                  }}
                  className="text-xs rounded-xl px-2 py-1 form-control min-w-[80px]"
                />
              </div>
              <button
                type="button"
                onClick={() => handleSaveEdit(index)}
                className="text-xs px-2 py-1 rounded-lg bg-[var(--theme-success)]/20 text-[var(--theme-success)] hover:bg-[var(--theme-success)]/30 transition-colors"
              >
                Save
              </button>
              <button
                type="button"
                onClick={handleCancelEdit}
                className="text-xs px-2 py-1 rounded-lg bg-[var(--theme-error)]/20 text-[var(--theme-error)] hover:bg-[var(--theme-error)]/30 transition-colors"
              >
                Cancel
              </button>
            </>
          ) : (
            <>
              <div className="flex-1 min-w-0 flex items-center gap-2">
                <span className="font-medium truncate">{creator.name || 'Unnamed creator'}</span>
                {creator.roles.length > 0 && (
                  <span className="flex flex-wrap gap-1">
                    {creator.roles.map((role) => (
                      <span key={role} className="text-xs px-2 py-0.5 rounded-full bg-[var(--theme-comic-accent)]/20 text-[var(--theme-comic-accent)]">
                        {role}
                      </span>
                    ))}
                  </span>
                )}
              </div>
              <button
                type="button"
                onClick={() => handleStartEdit(index, creator)}
                className="text-xs px-2 py-1 rounded-lg bg-[var(--theme-bg-hover)] text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)]/80 transition-colors"
              >
                Edit
              </button>
              <button
                type="button"
                onClick={() => handleRemove(index)}
                className="text-xs px-2 py-1 rounded-lg bg-[var(--theme-error)]/20 text-[var(--theme-error)] hover:bg-[var(--theme-error)]/30 transition-colors"
              >
                Remove
              </button>
            </>
          )}
        </div>
      ))}
      {creators.length === 0 && (
        <p className="text-xs text-[var(--theme-text-muted)]">No creators added yet.</p>
      )}
      <button
        type="button"
        onClick={handleAdd}
        className="w-full py-2 px-3 rounded-xl bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] text-[var(--theme-text-primary)] hover:bg-[var(--theme-bg-hover)] transition-colors text-sm font-medium"
      >
        + Add Creator
      </button>
    </div>
  )
}

interface QueueModalsProps {
  openModal: 'create' | 'edit' | 'reactivate' | 'dependency' | 'reposition' | 'migration' | 'addSeriesComicVine' | null
  createForm: QueueFormState
  editForm: QueueFormState
  /** Failure feedback for the Add Series submit, rendered inside the dialog. */
  createError?: string | null
  /** Failure feedback for the Edit Series save, rendered inside the dialog. */
  editError?: string | null
  setCreateForm: (next: QueueFormState) => void
  setEditForm: (next: QueueFormState) => void
  issuePreview: number | null
  issueParseError: string | null
  issueParseWarnings: string[]
  issueParseBreakdown: ParsedTokenBreakdown[]
  editingThread: Thread | ThreadListItem | null
  repositioningThread: ThreadListItem | null
  dependencyThread: ThreadListItem | null
  threadToMigrate: Thread | ThreadListItem | null
  showMigrationDialog: boolean
  reactivateThreadId: string
  setReactivateThreadId: (next: string) => void
  issuesToAdd: number
  setIssuesToAdd: (next: number) => void
  activeThreads: ThreadListItem[]
  completedThreads: ThreadListItem[]
  /**
   * Authoritative whole-queue active total, independent of the loaded page.
   * Drives the reposition slider range (issue #2568).
   */
  queueSize: number
  onCreateSubmit: (event: FormEvent) => Promise<void>
  onEditSubmit: (event: FormEvent) => Promise<void>
  /**
   * Reports whether the just-flushed edit created an undo point. The dialog
   * stays open in that case so its Undo bar is not unmounted (#4654).
   */
  onEditUndoAvailable?: (available: boolean) => void
  onReactivateSubmit: (event: FormEvent) => Promise<void>
  onRepositionConfirm: (targetPosition: number) => Promise<void> | void
  onDependencyChanged: () => Promise<void>
  onCloseCreate: () => void
  onCloseEdit: () => void
  onCloseReactivate: () => void
  onCloseReposition: () => void
  onCloseDependency: () => void
  onMigrationComplete: (thread: Thread) => Promise<void>
  onMigrationSkip: () => void
  onCloseMigration: () => void
  onOpenMigrationDialog: (thread: Thread | ThreadListItem) => void
  onOpenDependencies?: () => void
  onIssueChanged?: () => void
  onIssuesLoaded?: () => void
  isPendingCreate: boolean
  isPendingEdit: boolean
  isPendingReactivate: boolean
  /** True while the edit dialog's IssueToggleList is still loading. */
  isIssuesLoading?: boolean
  showRollNudge: boolean
  onDismissRollNudge: () => void
  onRollNudgeNavigate: () => void
  onCloseAddSeriesComicVine?: () => void
}

/**
 * Composes every Queue-page modal. State and lifecycle live in
 * `useQueueModals`; this module owns presentation only. Modals are mounted
 * individually so the page does not have to juggle nine conditional
 * subtrees inline.
 */
export function QueueModals({
  openModal,
  createForm,
  editForm,
  createError = null,
  editError = null,
  setCreateForm,
  setEditForm,
  issuePreview,
  issueParseError,
  issueParseWarnings,
  issueParseBreakdown,
  editingThread,
  repositioningThread,
  dependencyThread,
  threadToMigrate,
  showMigrationDialog,
  reactivateThreadId,
  setReactivateThreadId,
  issuesToAdd,
  setIssuesToAdd,
  activeThreads,
  completedThreads,
  queueSize,
  onCreateSubmit,
  onEditSubmit,
  onEditUndoAvailable,
  onReactivateSubmit,
  onRepositionConfirm,
  onDependencyChanged,
  onCloseCreate,
  onCloseEdit,
  onCloseReactivate,
  onCloseReposition,
  onCloseDependency,
  onMigrationComplete,
  onMigrationSkip,
  onCloseMigration,
  onOpenMigrationDialog,
  onOpenDependencies,
  onIssueChanged,
  onIssuesLoaded,
  isPendingCreate,
  isPendingEdit,
  isPendingReactivate,
  isIssuesLoading = false,
  showRollNudge,
  onDismissRollNudge,
  onRollNudgeNavigate,
  onCloseAddSeriesComicVine,
}: QueueModalsProps) {
  // Ref for the Edit dialog's deferred issue list: flush queued issue
  // mutations when Save is clicked; closing without saving discards them.
  const editIssueListRef = useRef<IssueToggleListHandle>(null)
  const [hasPendingIssueEdits, setHasPendingIssueEdits] = useState(false)
  // Which dialog's unsaved draft the "Discard changes?" prompt is guarding.
  const [discardPrompt, setDiscardPrompt] = useState<'create' | 'edit' | null>(null)
  // Verbatim "Issues already read" text. A numeric input sanitizes a lone "-"
  // to an empty value, so "-1" used to become "01" and silently coerce to 1
  // with no inline error (#4181 / MQA-QUEUE-008). Holding the typed text keeps
  // invalid entries visible so they can report themselves and block Create.
  const [lastReadInput, setLastReadInput] = useState('')

  useEffect(() => {
    if (openModal !== 'edit') setHasPendingIssueEdits(false)
    setDiscardPrompt((current) => (current !== null && openModal !== current ? null : current))
  }, [openModal])

  useEffect(() => {
    if (openModal !== 'create') setLastReadInput('')
  }, [openModal])

  const initialCredits = editingThread ? getManualCreatorCreditList(editingThread) : []
  const editFormIsDirty =
    editingThread != null &&
    (editForm.title !== editingThread.title ||
      editForm.format !== editingThread.format ||
      editForm.notes !== (editingThread.notes ?? '') ||
      editForm.issuesRemaining !== editingThread.issues_remaining ||
      JSON.stringify(editForm.manualCreatorCredits) !== JSON.stringify(initialCredits))
  const editHasUnsavedChanges = editFormIsDirty || hasPendingIssueEdits

  const handleEditClose = () => {
    if (editHasUnsavedChanges) {
      setDiscardPrompt('edit')
      return
    }
    onCloseEdit()
  }

  // An Add Series draft is dirty once any field differs from a fresh draft
  // (#5612 / MQA-QUEUE-008). The verbatim "Issues already read" text counts too
  // because an invalid entry is held outside the form state.
  const createFormIsDirty =
    createForm.title !== DEFAULT_CREATE_STATE.title ||
    createForm.format !== DEFAULT_CREATE_STATE.format ||
    createForm.issues !== DEFAULT_CREATE_STATE.issues ||
    createForm.notes !== DEFAULT_CREATE_STATE.notes ||
    createForm.lastIssueRead !== DEFAULT_CREATE_STATE.lastIssueRead ||
    createForm.manualCreatorCredits.length > 0 ||
    lastReadInput !== ''

  const handleCreateClose = () => {
    if (createFormIsDirty) {
      setDiscardPrompt('create')
      return
    }
    onCloseCreate()
  }

  const handleEditSubmit = async (event: FormEvent) => {
    // Cancel the native submit synchronously. The form's default action is a
    // full-page reload, and the browser performs it as soon as this handler
    // yields at its first `await` — so a preventDefault() reached through
    // `onEditSubmit` after the flush arrives too late. That reload aborted the
    // queued issue creates in flight, so every pending chip after the first was
    // silently dropped (#3309).
    event.preventDefault()
    // Flush deferred issue mutations first so the dialog's Save commits
    // everything atomically from the user's perspective.
    try {
      await editIssueListRef.current?.flush()
    } catch (error) {
      // A failed issue mutation keeps the dialog open so the reader can read
      // the inline error and retry. The thread edit is not applied yet.
      console.error('Failed to flush issue mutations:', error)
      return
    }
    // The parent owns dialog lifecycle; tell it when a committed create left
    // an undo point so it does not close the dialog and unmount the undo bar.
    onEditUndoAvailable?.(Boolean(editIssueListRef.current?.hasUndoPoint()))
    await onEditSubmit(event)
  }

  // Validate that title is not empty or whitespace-only
  const isTitleValid = (title: string) => title.trim().length > 0
  const createTitleError = !isTitleValid(createForm.title)
  const editTitleError = !isTitleValid(editForm.title)

  // Advisory possible-existing-volume checks (#3612). Both run only while
  // their dialog is open, and neither gates the submit button: a warning is
  // context for the reader, never a block on a legitimate same-named volume.
  const createDuplicates = usePotentialDuplicates({
    title: openModal === 'create' ? createForm.title : '',
    format: createForm.format,
    enabled: openModal === 'create',
  })
  const editDuplicates = usePotentialDuplicates({
    title: openModal === 'edit' ? editForm.title : '',
    format: editForm.format,
    excludeThreadId: editingThread?.id,
    enabled: openModal === 'edit' && editingThread != null,
  })

  // "Issues already read" accepts a whole count from zero through the parsed
  // issue total. Fractional, negative, or out-of-range entries report inline
  // and keep Create Series disabled instead of being silently clamped (#4181).
  const trimmedLastRead = lastReadInput.trim()
  const lastReadCount = trimmedLastRead === ''
    ? 0
    : /^\d+$/.test(trimmedLastRead)
      ? Number(trimmedLastRead)
      : null
  const lastReadError =
    lastReadCount === null
      ? 'Issues already read must be a whole number of 0 or more.'
      : issuePreview !== null && lastReadCount > issuePreview
        ? `Issues already read cannot be more than the ${issuePreview} issues listed above.`
        : null

  return (
    <>
      <Modal isOpen={openModal === 'create'} title="Add Series" onClose={handleCreateClose}>
        <form className="space-y-4" onSubmit={onCreateSubmit}>
          <div className="space-y-2">
            <label
              htmlFor="create-thread-title"
              className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
            >
              Title
            </label>
            <input
              id="create-thread-title"
              value={createForm.title}
              onChange={(event) => setCreateForm({ ...createForm, title: event.target.value })}
              className={`w-full rounded-xl px-3 py-2 text-sm form-control ${createTitleError ? 'border-[var(--theme-danger)] focus:border-[var(--theme-focus-ring)] focus:ring-[var(--theme-focus-ring)]/20' : ''}`}
              required
              aria-invalid={createTitleError}
              aria-describedby={createTitleError ? 'create-title-error' : undefined}
            />
            {createTitleError && (
              <p id="create-title-error" className="text-xs text-[var(--theme-danger)]" role="alert">
                Title cannot be empty or whitespace only
              </p>
            )}
            <PotentialDuplicateAdvisory
              candidateKey={`create|${createForm.title.trim()}|${createForm.format}`}
              matches={createDuplicates.matches}
              isChecking={createDuplicates.isChecking}
              isError={createDuplicates.isError}
            />
          </div>
          <div className="space-y-2">
            <label
              htmlFor="create-thread-format"
              className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
            >
              Format
            </label>
            <FormatSelect
              id="create-thread-format"
              value={createForm.format}
              onChange={(value) => setCreateForm({ ...createForm, format: value })}
              required
            />
          </div>

          <div className="space-y-2">
            <label
              htmlFor="create-thread-issues"
              className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
            >
              Issues
            </label>
            <input
              id="create-thread-issues"
              type="text"
              value={createForm.issues}
              onChange={(event) => setCreateForm({ ...createForm, issues: event.target.value })}
              className="w-full rounded-xl px-3 py-2 text-sm form-control"
              placeholder="0-25 or 0, ½, Annual 1, 5-7"
              required
            />
            {issuePreview !== null && (
              <div className="space-y-1">
                <p className="text-xs text-[var(--theme-text-muted)]">
                  Will create {issuePreview} issue{issuePreview !== 1 ? 's' : ''}
                </p>
                {issueParseWarnings.length > 0 && (
                  <div className="space-y-1" data-testid="issue-parse-warnings">
                    {issueParseWarnings.map((warning, idx) => (
                      <p key={idx} className="text-xs text-[var(--theme-warning)] flex items-start gap-1">
                        <span aria-hidden="true">⚠</span>
                        {warning}
                      </p>
                    ))}
                  </div>
                )}
                {issueParseBreakdown.length > 0 && (
                  <details className="group" data-testid="issue-parse-breakdown">
                    <summary className="text-xs text-[var(--theme-text-dim)] cursor-pointer hover:text-[var(--theme-text-muted)] flex items-center gap-1 select-none">
                      <span
                        aria-hidden="true"
                        className="transition-transform motion-reduce:transition-none group-open:rotate-90"
                      >
                        ▸
                      </span>
                      Show issue breakdown
                    </summary>
                    <div className="mt-1 ml-4 space-y-0.5 border-l border-[var(--theme-border)] pl-2">
                      {issueParseBreakdown.map((item, idx) => (
                        <div key={idx} className="text-xs flex items-start gap-1">
                          <span className="text-[var(--theme-text-dim)] break-all">{item.token}:</span>
                          <span className="text-[var(--theme-text-muted)] flex flex-wrap gap-1">
                            {item.parsedIssues.map((issue, i) => (
                              <span
                                key={i}
                                className={`px-1.5 py-0.5 rounded text-xs ${
                                  item.type === 'unrecognized-literal'
                                    ? 'bg-[var(--theme-warning)]/15 text-[var(--theme-warning)]'
                                    : 'text-[var(--theme-text-primary)]'
                                }`}
                              >
                                {issue}
                              </span>
                            ))}
                          </span>
                        </div>
                      ))}
                    </div>
                  </details>
                )}
              </div>
            )}
            <p className="text-xs text-[var(--theme-text-muted)]">
              Enter the exact issues you want to track, such as 71. You do not need to add earlier
              issues.
            </p>
            {issueParseError && <p className="text-xs text-[var(--theme-danger)]">{issueParseError}</p>}
          </div>
          <div className="space-y-2">
            <label
              htmlFor="create-thread-last-read"
              className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
            >
              Issues already read (optional)
            </label>
            <input
              id="create-thread-last-read"
              type="text"
              inputMode="numeric"
              autoComplete="off"
              placeholder="0"
              value={lastReadInput}
              onChange={(event: ChangeEvent<HTMLInputElement>) => {
                // Keep the typed value verbatim so an out-of-range, negative,
                // or fractional entry can report itself instead of being
                // silently clamped to an accepted count (#4181).
                const rawValue = event.target.value
                setLastReadInput(rawValue)
                const trimmed = rawValue.trim()
                setCreateForm({
                  ...createForm,
                  lastIssueRead: /^\d+$/.test(trimmed) ? Number(trimmed) : 0,
                })
              }}
              aria-invalid={lastReadError !== null}
              aria-describedby={
                lastReadError !== null ? 'create-thread-last-read-error' : undefined
              }
              className={`w-full rounded-xl px-3 py-2 text-sm form-control ${
                lastReadError !== null
                  ? 'border-[var(--theme-danger)] focus:border-[var(--theme-focus-ring)] focus:ring-[var(--theme-focus-ring)]/20'
                  : ''
              }`}
            />
            {lastReadError !== null ? (
              <p
                id="create-thread-last-read-error"
                className="text-xs text-[var(--theme-danger)]"
                role="alert"
              >
                {lastReadError}
              </p>
            ) : (
              <p className="text-xs text-[var(--theme-text-muted)]">
                Enter a count from the issue list above, not an issue number.
              </p>
            )}
            {lastReadError === null && lastReadCount !== null && lastReadCount > 0 && issuePreview !== null && (
              <p className="text-xs text-[var(--theme-text-muted)]">
                First {lastReadCount} issues (in creation order) of {issuePreview} will
                be marked as read
              </p>
            )}
          </div>

          <div className="space-y-2">
            <label
              htmlFor="create-thread-notes"
              className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
            >
              Notes
            </label>
            <textarea
              id="create-thread-notes"
              value={createForm.notes}
              onChange={(event) => setCreateForm({ ...createForm, notes: event.target.value })}
              className="w-full rounded-xl px-3 py-2 text-sm form-control min-h-[80px]"
            />
          </div>
          <CreatorInput
            creators={createForm.manualCreatorCredits}
            onChange={(next) => setCreateForm({ ...createForm, manualCreatorCredits: next })}
          />
          {createError && (
            <p
              role="alert"
              data-testid="create-thread-error"
              className="rounded-xl border border-[var(--theme-danger)] bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-danger)]"
            >
              {createError}
            </p>
          )}
          <button
            type="submit"
            disabled={
              isPendingCreate || issueParseError !== null || createTitleError || lastReadError !== null
            }
            className="w-full py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
          >
            {isPendingCreate ? 'Adding...' : 'Create Series'}
          </button>
        </form>
      </Modal>

      <Modal
        isOpen={openModal === 'edit'}
        title="Edit Series"
        onClose={handleEditClose}
        overlayClassName="edit-modal__overlay"
      >
        <div className="space-y-4">
          <form id="edit-thread-form" className="space-y-4" onSubmit={handleEditSubmit}>
            <div className="space-y-2">
              <label
                htmlFor="edit-thread-title"
                className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
              >
                Title
              </label>
              <input
                id="edit-thread-title"
                value={editForm.title}
                onChange={(event) => setEditForm({ ...editForm, title: event.target.value })}
                className={`w-full rounded-xl px-3 py-2 text-sm form-control ${editTitleError ? 'border-[var(--theme-danger)] focus:border-[var(--theme-focus-ring)] focus:ring-[var(--theme-focus-ring)]/20' : ''}`}
                required
                aria-invalid={editTitleError}
                aria-describedby={editTitleError ? 'edit-title-error' : undefined}
              />
              {editTitleError && (
                <p id="edit-title-error" className="text-xs text-[var(--theme-danger)]" role="alert">
                  Title cannot be empty or whitespace only
                </p>
              )}
              <PotentialDuplicateAdvisory
                candidateKey={`edit|${editingThread?.id ?? 'none'}|${editForm.title.trim()}|${editForm.format}`}
                matches={editDuplicates.matches}
                isChecking={editDuplicates.isChecking}
                isError={editDuplicates.isError}
              />
            </div>

            <div className="space-y-2">
              <label
                htmlFor="edit-thread-format"
                className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
              >
                Format
              </label>
              <FormatSelect
                id="edit-thread-format"
                value={editForm.format}
                onChange={(value) => setEditForm({ ...editForm, format: value })}
                required
              />
            </div>

            {editingThread != null && editingThread.total_issues == null && (
              <div className="space-y-2">
                <label
                  htmlFor="edit-thread-issues-remaining"
                  className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
                >
                  Issues Remaining
                </label>
                <input
                  id="edit-thread-issues-remaining"
                  type="number"
                  min="0"
                  value={editForm.issuesRemaining}
                  onChange={(event: ChangeEvent<HTMLInputElement>) =>
                    setEditForm({
                      ...editForm,
                      issuesRemaining: Number.parseInt(event.target.value, 10) || 0,
                    })
                  }
                  className="w-full rounded-xl px-3 py-2 text-sm form-control"
                />
              </div>
            )}

            <div className="space-y-2">
              <label
                htmlFor="edit-thread-notes"
                className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]"
              >
                Notes
              </label>
              <textarea
                id="edit-thread-notes"
                value={editForm.notes}
                onChange={(event) => setEditForm({ ...editForm, notes: event.target.value })}
                className="w-full rounded-xl px-3 py-2 text-sm form-control min-h-[80px]"
              />
            </div>
            <CreatorInput
              creators={editForm.manualCreatorCredits}
              onChange={(next) => setEditForm({ ...editForm, manualCreatorCredits: next })}
            />

            {editingThread != null && editingThread.total_issues == null && (
              <div className="space-y-2 pt-2 border-t border-[var(--theme-border)]">
                <button
                  type="button"
                  onClick={() => onOpenMigrationDialog(editingThread)}
                  className="edit-modal__migration-button w-full py-3 px-4 bg-[var(--theme-comic-accent)]/10 border border-[var(--theme-comic-accent)]/30 rounded-xl text-left text-xs font-black text-[var(--theme-comic-accent)] hover:bg-[var(--theme-comic-accent)]/20 transition-all flex items-center gap-3"
                >
                  <span className="text-lg">📊</span>
                  <div className="flex-1">
                    <div className="font-bold">Migrate to Issue Tracking</div>
                    <div className="font-normal text-[var(--theme-text-muted)] mt-0.5">
                      Track individual issues instead of remaining count
                    </div>
                  </div>
                </button>
              </div>
            )}
          </form>

          {editingThread && editingThread.total_issues != null && (
            <IssueToggleList
              ref={editIssueListRef}
              threadId={editingThread.id}
              deferred
              onOpenDependencies={onOpenDependencies}
              onIssueChanged={onIssueChanged}
              onLoad={onIssuesLoaded}
              onPendingMutationsChange={setHasPendingIssueEdits}
            />
          )}

          {editError && (
            <p
              role="alert"
              data-testid="edit-thread-error"
              className="rounded-xl border border-[var(--theme-danger)] bg-[var(--theme-bg-panel)] p-3 text-sm text-[var(--theme-danger)]"
            >
              {editError}
            </p>
          )}

          <div className="flex flex-col-reverse sm:flex-row gap-2">
            <button
              type="button"
              onClick={onCloseEdit}
              className="min-h-11 rounded-xl border border-[var(--theme-border)] px-4 text-sm font-bold text-[var(--theme-text-muted)] hover:bg-[var(--theme-bg-hover)] hover:text-[var(--theme-text-primary)] transition-colors"
            >
              Cancel
            </button>
            <button
              type="submit"
              form="edit-thread-form"
              disabled={isPendingEdit || isIssuesLoading || editTitleError}
              className="flex-1 py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
            >
              {isIssuesLoading ? 'Loading issues...' : isPendingEdit ? 'Saving...' : 'Save Changes'}
            </button>
          </div>
        </div>
      </Modal>

      <Modal
        isOpen={discardPrompt !== null}
        title="Discard changes?"
        onClose={() => setDiscardPrompt(null)}
        data-testid={
          discardPrompt === 'create' ? 'discard-create-changes-dialog' : 'discard-edit-changes-dialog'
        }
      >
        <div className="space-y-4">
          <p className="text-sm text-[var(--theme-text-muted)]">
            Your unsaved title, format, notes, creator, or issue changes will be discarded.
          </p>
          <div className="flex flex-col-reverse sm:flex-row gap-2 sm:justify-end">
            <button
              type="button"
              onClick={() => setDiscardPrompt(null)}
              className="min-h-11 sm:min-h-9 rounded-lg border border-[var(--theme-border)] px-4 py-2 text-xs font-bold text-[var(--theme-text-muted)] hover:text-[var(--theme-text-primary)] transition-colors"
            >
              Keep editing
            </button>
            <button
              type="button"
              onClick={() => {
                const target = discardPrompt
                setDiscardPrompt(null)
                if (target === 'create') onCloseCreate()
                else onCloseEdit()
              }}
              className="min-h-11 sm:min-h-9 rounded-lg bg-[var(--theme-danger)] px-4 py-2 text-xs font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-danger-hover)] transition-colors"
            >
              Discard changes
            </button>
          </div>
        </div>
      </Modal>

      <Modal
        isOpen={openModal === 'reactivate'}
        title="Add Back to Queue"
        onClose={onCloseReactivate}
      >
        <form className="space-y-4" onSubmit={onReactivateSubmit}>
          <div className="space-y-2">
            <label className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">
              Finished Series
            </label>
            <select
              value={reactivateThreadId}
              onChange={(event) => setReactivateThreadId(event.target.value)}
              className="w-full rounded-xl px-3 py-2 text-sm form-control"
              required
            >
              <option value="">Select a series...</option>
              {completedThreads.map((thread) => (
                <option key={thread.id} value={String(thread.id)}>
                  {thread.title} ({thread.format})
                </option>
              ))}
            </select>
          </div>
          <div className="space-y-2">
            <label className="text-[10px] font-bold uppercase tracking-widest text-[var(--theme-text-dim)]">
              Issues to Add
            </label>
            <input
              type="number"
              min="1"
              value={issuesToAdd}
              onChange={(event) => setIssuesToAdd(Number.parseInt(event.target.value, 10) || 1)}
              className="w-full rounded-xl px-3 py-2 text-sm form-control"
              required
            />
          </div>
          <button
            type="submit"
            disabled={isPendingReactivate}
            className="w-full py-3 rounded-xl bg-[var(--theme-primary-action)] font-black text-[var(--theme-primary-action-text)] hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60"
          >
            {isPendingReactivate ? 'Adding to queue...' : 'Add to Queue'}
          </button>
        </form>
      </Modal>

      <Modal
        isOpen={openModal === 'reposition' && repositioningThread !== null}
        title={`Reposition: ${repositioningThread?.title ?? ''}`}
        onClose={onCloseReposition}
        data-testid="position-slider-modal"
      >
        {repositioningThread && (
          <PositionSlider
            threads={activeThreads}
            currentThread={repositioningThread}
            onPositionSelect={onRepositionConfirm}
            onCancel={onCloseReposition}
            queueSize={queueSize}
          />
        )}
      </Modal>

      <DependencyBuilder
        thread={dependencyThread}
        isOpen={openModal === 'dependency'}
        onClose={onCloseDependency}
        onChanged={async () => {
          await onDependencyChanged()
        }}
      />

      {showMigrationDialog && threadToMigrate && (
        <MigrationDialog
          thread={threadToMigrate}
          onComplete={onMigrationComplete}
          onSkip={onMigrationSkip}
          onClose={onCloseMigration}
        />
      )}

      {showRollNudge && (
        <Modal
          isOpen={true}
          title="Ready to roll?"
          onClose={onDismissRollNudge}
          data-testid="roll-nudge-modal"
        >
          <div className="space-y-4">
            <p className="text-[var(--theme-text-primary)]">
              You've created your first series! Ready to start reading?
            </p>
            <div className="flex gap-3">
              <button
                type="button"
                onClick={onRollNudgeNavigate}
                className="flex-1 bg-[var(--theme-primary-action)] hover:bg-[var(--theme-primary-action-hover)] text-[var(--theme-primary-action-text)] font-semibold py-3 px-4 rounded-lg transition-colors"
              >
                Let's Roll!
              </button>
              <button
                type="button"
                onClick={onDismissRollNudge}
                className="flex-1 bg-[var(--theme-bg-panel)] border border-[var(--theme-border)] text-[var(--theme-text-primary)] font-semibold py-3 px-4 rounded-lg transition-colors hover:bg-[var(--theme-bg-hover)]"
              >
                Maybe Later
              </button>
            </div>
          </div>
        </Modal>
      )}

      {openModal === 'addSeriesComicVine' && (
        <AddSeriesFromComicVineDialog
          isOpen={true}
          onClose={onCloseAddSeriesComicVine ?? (() => {})}
          onAdded={() => {
            // The dialog's onAdded callback handles cache invalidation internally
          }}
        />
      )}
    </>
  )
}
