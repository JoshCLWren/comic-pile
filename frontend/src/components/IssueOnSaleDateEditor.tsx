import { useEffect, useId, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { invalidateAfterIssueEdit } from '../query/cacheEffects'
import { issuesApi } from '../services/api-issues'
import type { IssueOnSaleDateResponse } from '../services/api-issues'
import { getApiErrorDetail } from '../utils/apiError'

/**
 * Validate one reader-entered on-sale day.
 *
 * The native contract accepts only an exact `YYYY-MM-DD` calendar day (or
 * `null` to clear it). An empty input is valid and means "unknown". A browser
 * date input normally prevents anything else, but the value is still checked
 * here because tests, autofill and programmatic callers can supply text.
 */
export function onSaleDateInputError(raw: string): string | null {
  const value = raw.trim()
  if (value === '') return null
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value)
  if (!match) {
    return 'Enter the on-sale date as YYYY-MM-DD, or leave it empty.'
  }
  const year = Number(match[1])
  const month = Number(match[2])
  const day = Number(match[3])
  const parsed = new Date(Date.UTC(year, month - 1, day))
  if (
    parsed.getUTCFullYear() !== year ||
    parsed.getUTCMonth() !== month - 1 ||
    parsed.getUTCDate() !== day
  ) {
    return 'That on-sale date does not exist. Choose a real calendar day.'
  }
  return null
}

export interface OnSaleDateFieldProps {
  /** Controlled `YYYY-MM-DD` value; empty means no date. */
  value: string
  onChange: (value: string) => void
  id?: string
  label?: string
  helperText?: string
  error?: string | null
  disabled?: boolean
  compact?: boolean
}

/**
 * The shared accessible date field used by manual Add Series/Add Issue and by
 * the exact-issue editor. Callers own the value and any server error; this
 * control only renders the label, input and described-by messages.
 */
export function OnSaleDateField({
  value,
  onChange,
  id,
  label = 'On-sale date (optional)',
  helperText,
  error = null,
  disabled = false,
  compact = false,
}: OnSaleDateFieldProps) {
  const generatedId = useId()
  const inputId = id ?? `on-sale-date-${generatedId}`
  const errorId = `${inputId}-error`
  const helpId = `${inputId}-help`
  const describedBy = [
    error ? errorId : null,
    helperText && !error ? helpId : null,
  ].filter((candidate): candidate is string => candidate !== null).join(' ') || undefined

  return (
    <div className={compact ? 'space-y-1' : 'space-y-2'}>
      <label
        htmlFor={inputId}
        className="block text-sm font-medium text-[var(--theme-text-dim)]"
      >
        {label}
      </label>
      <input
        id={inputId}
        type="date"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        disabled={disabled}
        aria-invalid={error ? true : undefined}
        aria-describedby={describedBy}
        className={`form-control w-full min-w-0 rounded-xl px-3 py-2.5 text-base md:text-sm ${
          error ? 'border-[var(--theme-danger)]' : ''
        }`}
      />
      {helperText && !error && (
        <p id={helpId} className="text-xs text-[var(--theme-text-muted)]">
          {helperText}
        </p>
      )}
      {error && (
        <p id={errorId} role="alert" className="text-xs text-[var(--theme-danger)]">
          {error}
        </p>
      )}
    </div>
  )
}

export interface IssueOnSaleDateEditorProps {
  /** Exact owned canonical issue id; the write always targets this row. */
  issueId: number
  /** Owning thread, used to refresh every affected projection after a save. */
  threadId: number
  initialDate?: string | null
  issueLabel?: string
  compact?: boolean
  /** Notified with the stored date so a host can reconcile its own snapshot. */
  onSaved?: (date: string | null) => void
  /** Injectable write seam; defaults to the production issue service. */
  saveDate?: (issueId: number, date: string | null) => Promise<IssueOnSaleDateResponse>
}

/**
 * Set, postpone or clear the on-sale date of one exact owned issue.
 *
 * This is the manual availability editor independent of ComicVine mapping: an
 * unmapped issue is fully editable, and the write is the canonical per-issue
 * PATCH rather than creating a second issue row. A successful write refreshes
 * the shared Thread/Queue/Roll/Reading List projections through
 * {@link invalidateAfterIssueEdit}; a failed write keeps the draft visible with
 * the server's actionable detail.
 */
export default function IssueOnSaleDateEditor({
  issueId,
  threadId,
  initialDate = null,
  issueLabel,
  compact = false,
  onSaved,
  saveDate = issuesApi.onSaleDate,
}: IssueOnSaleDateEditorProps) {
  const queryClient = useQueryClient()
  const [isOpen, setIsOpen] = useState(false)
  const [savedDate, setSavedDate] = useState<string | null>(initialDate)
  const [draft, setDraft] = useState(initialDate ?? '')
  const [error, setError] = useState<string | null>(null)
  const inputError = onSaleDateInputError(draft)

  useEffect(() => {
    if (isOpen) return
    setSavedDate(initialDate)
    setDraft(initialDate ?? '')
  }, [initialDate, isOpen])

  const mutation = useMutation({
    mutationFn: (date: string | null) => saveDate(issueId, date),
    onSuccess: async (response) => {
      setSavedDate(response.on_sale_date)
      setDraft(response.on_sale_date ?? '')
      setError(null)
      onSaved?.(response.on_sale_date)
      await invalidateAfterIssueEdit(queryClient, threadId)
      setIsOpen(false)
    },
    onError: (mutationError: unknown) => {
      setError(getApiErrorDetail(mutationError))
    },
  })

  const save = () => {
    if (inputError) {
      setError(inputError)
      return
    }
    setError(null)
    mutation.mutate(draft.trim() === '' ? null : draft.trim())
  }

  const clear = () => {
    setDraft('')
    setError(null)
    mutation.mutate(null)
  }

  const cancel = () => {
    setDraft(savedDate ?? '')
    setError(null)
    setIsOpen(false)
  }

  if (!isOpen) {
    return (
      <button
        type="button"
        onClick={() => setIsOpen(true)}
        aria-expanded={false}
        className={[
          'rounded-lg border border-[var(--theme-border)] font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--theme-focus-ring)]',
          compact ? 'min-h-9 px-2 text-[11px]' : 'min-h-11 px-3 text-xs',
        ].join(' ')}
        data-testid={`on-sale-date-open-${issueId}`}
      >
        {savedDate ? `On sale ${savedDate}` : 'Set on-sale date'}
      </button>
    )
  }

  const editorLabel = issueLabel ? ` for ${issueLabel}` : ''
  return (
    <section
      aria-label={`On-sale date${editorLabel}`}
      className={[
        'space-y-2 rounded-xl border border-[var(--theme-border)] bg-[var(--theme-bg-panel)]',
        compact ? 'basis-full p-2' : 'p-3',
      ].join(' ')}
      data-testid={`on-sale-date-editor-${issueId}`}
    >
      <OnSaleDateField
        value={draft}
        onChange={(value) => {
          setDraft(value)
          setError(null)
        }}
        disabled={mutation.isPending}
        error={error ?? inputError}
        label={`On-sale date${editorLabel}`}
        helperText="Roll holds this issue until its release day. Leave empty when the date is unknown."
        compact={compact}
      />
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          onClick={save}
          disabled={mutation.isPending || inputError !== null}
          className="min-h-11 rounded-lg bg-[var(--theme-primary-action)] px-3 text-xs font-black text-[var(--theme-primary-action-text)] transition-colors hover:bg-[var(--theme-primary-action-hover)] disabled:opacity-60 sm:min-h-9"
        >
          {mutation.isPending ? 'Saving…' : 'Save date'}
        </button>
        {savedDate != null && (
          <button
            type="button"
            onClick={clear}
            disabled={mutation.isPending}
            className="min-h-11 rounded-lg border border-[var(--theme-border)] px-3 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] disabled:opacity-60 sm:min-h-9"
          >
            Clear date
          </button>
        )}
        <button
          type="button"
          onClick={cancel}
          disabled={mutation.isPending}
          className="min-h-11 rounded-lg px-3 text-xs font-bold text-[var(--theme-text-muted)] transition-colors hover:text-[var(--theme-text-primary)] disabled:opacity-60 sm:min-h-9"
        >
          Cancel
        </button>
      </div>
    </section>
  )
}
